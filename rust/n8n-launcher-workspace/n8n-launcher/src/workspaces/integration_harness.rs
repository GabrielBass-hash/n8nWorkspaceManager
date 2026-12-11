//! Harness d'intégration : mocks n8n, GitHub, SSH, Docker pour tests déterministes.

#![allow(unused)]
#![allow(unused_variables)]
#![allow(clippy::all)]

use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use crate::core::config::ConfigStore;
use crate::core::models::{AppConfig, DbConfig, DbMode, ServerConfig, Workspace, WorkspaceState};
use crate::docker::manager::DockerManager;
use crate::workspaces::manager::WorkspaceManager;

/// ========================================================================
/// Faux serveur n8n (HTTP in-process)
/// ========================================================================

pub struct MockN8nServer {
    _thread: Option<thread::JoinHandle<()>>,
    _stop: Arc<std::sync::atomic::AtomicBool>,
    port: u16,
    routes: Arc<Mutex<HashMap<String, (u16, String)>>>,
    requests: Arc<Mutex<Vec<CapturedRequest>>>,
}

#[derive(Clone, Debug)]
pub struct CapturedRequest {
    pub method: String,
    pub path: String,
    pub body: Option<serde_json::Value>,
    pub headers: HashMap<String, String>,
}

impl MockN8nServer {
    pub fn new() -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let routes = Arc::new(Mutex::new(HashMap::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let thread_routes = routes.clone();
        let thread_requests = requests.clone();
        let thread_stop = stop.clone();
        let thread = thread::spawn(move || {
            loop {
                if thread_stop.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let routes = thread_routes.clone();
                        let requests = thread_requests.clone();
                        thread::spawn(move || {
                            let mut buf = [0u8; 8192];
                            let n = match stream.read(&mut buf) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => n,
                            };
                            let text = match std::str::from_utf8(&buf[..n]) {
                                Ok(t) => t,
                                Err(_) => return,
                            };
                            let (method, path, headers, body) = match parse_http_request(text) {
                                Some(v) => v,
                                None => return,
                            };
                            requests.lock().unwrap().push(CapturedRequest {
                                method: method.clone(),
                                path: path.clone(),
                                body: body.clone(),
                                headers: headers.clone(),
                            });
                            let (status, body) = {
                                let routes_lock = routes.lock().unwrap();
                                routes_lock
                                    .get(&path)
                                    .cloned()
                                    .unwrap_or((404, r#"{"error":"not found"}"#.to_string()))
                            };
                            let resp = format!(
                                "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                status,
                                body.len(),
                                body
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            _thread: Some(thread),
            _stop: stop,
            port,
            routes,
            requests,
        })
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn set_route(&self, path: &str, status: u16, body: &str) {
        self.routes
            .lock()
            .unwrap()
            .insert(path.to_string(), (status, body.to_string()));
    }

    pub fn get_requests(&self) -> Vec<CapturedRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn clear_requests(&self) {
        self.requests.lock().unwrap().clear();
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for MockN8nServer {
    fn drop(&mut self) {
        self._stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

fn parse_http_request(
    text: &str,
) -> Option<(
    String,
    String,
    HashMap<String, String>,
    Option<serde_json::Value>,
)> {
    let (head, body_str) = text.split_once("\r\n\r\n").unwrap_or((text, ""));
    let mut lines = head.lines();
    let request_line = lines.next()?;
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return None;
    }
    let method = parts[0].to_string();
    let path = parts[1].to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(": ") {
            headers.insert(k.to_string(), v.to_string());
        }
    }
    let body = if body_str.is_empty() {
        None
    } else {
        serde_json::from_str(body_str).ok()
    };
    Some((method, path, headers, body))
}

/// ========================================================================
/// Faux serveur GitHub (API REST in-process)
/// ========================================================================

pub struct MockGitHubServer {
    _thread: Option<thread::JoinHandle<()>>,
    _stop: Arc<std::sync::atomic::AtomicBool>,
    port: u16,
    repos: Arc<Mutex<HashMap<String, MockRepo>>>,
    requests: Arc<Mutex<Vec<CapturedRequest>>>,
}

#[derive(Clone, Debug)]
pub struct MockRepo {
    pub owner: String,
    pub name: String,
    pub default_branch: String,
    pub workflows: HashMap<String, serde_json::Value>,
    pub workflow_runs: Vec<serde_json::Value>,
    pub secrets: HashMap<String, String>,
}

impl MockGitHubServer {
    pub fn new() -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let repos = Arc::new(Mutex::new(HashMap::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let thread_repos = repos.clone();
        let thread_requests = requests.clone();
        let thread_stop = stop.clone();
        let thread = thread::spawn(move || {
            loop {
                if thread_stop.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let repos = thread_repos.clone();
                        let requests = thread_requests.clone();
                        thread::spawn(move || {
                            let mut buf = [0u8; 8192];
                            let n = match stream.read(&mut buf) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => n,
                            };
                            let text = match std::str::from_utf8(&buf[..n]) {
                                Ok(t) => t,
                                Err(_) => return,
                            };
                            let (method, path, headers, body) = match parse_http_request(text) {
                                Some(v) => v,
                                None => return,
                            };
                            requests.lock().unwrap().push(CapturedRequest {
                                method: method.clone(),
                                path: path.clone(),
                                body: body.clone(),
                                headers: headers.clone(),
                            });
                            let (status, resp_body) =
                                handle_github_request(method, path, headers, body, &repos);
                            let resp = format!(
                                "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                status,
                                resp_body.len(),
                                resp_body
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            _thread: Some(thread),
            _stop: stop,
            port,
            repos,
            requests,
        })
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn create_repo(&self, owner: &str, name: &str, default_branch: &str) {
        let key = format!("{}/{}", owner, name);
        self.repos.lock().unwrap().insert(
            key,
            MockRepo {
                owner: owner.to_string(),
                name: name.to_string(),
                default_branch: default_branch.to_string(),
                workflows: HashMap::new(),
                workflow_runs: Vec::new(),
                secrets: HashMap::new(),
            },
        );
    }

    pub fn add_workflow_run(&self, owner: &str, name: &str, run: serde_json::Value) {
        let key = format!("{}/{}", owner, name);
        self.repos
            .lock()
            .unwrap()
            .get_mut(&key)
            .unwrap()
            .workflow_runs
            .push(run);
    }

    pub fn get_requests(&self) -> Vec<CapturedRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for MockGitHubServer {
    fn drop(&mut self) {
        self._stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

fn handle_github_request(
    method: String,
    path: String,
    headers: HashMap<String, String>,
    body: Option<serde_json::Value>,
    repos: &Arc<Mutex<HashMap<String, MockRepo>>>,
) -> (u16, String) {
    let auth = headers.get("authorization").cloned().unwrap_or_default();
    let _token = auth.strip_prefix("Bearer ").unwrap_or(&auth);

    let parts: Vec<&str> = path.split('/').collect();
    if parts.len() < 4 || parts[1] != "repos" {
        return (404, r#"{"message":"Not Found"}"#.to_string());
    }
    let owner = parts[2];
    let name = parts[3];
    let key = format!("{}/{}", owner, name);

    let repos_lock = repos.lock().unwrap();
    let repo = match repos_lock.get(&key) {
        Some(r) => r,
        None => return (404, r#"{"message":"Not Found"}"#.to_string()),
    };

    match (&method[..], &path[..]) {
        ("GET", p) if p == &format!("/repos/{}/{}", owner, name) => {
            (200, serde_json::json!({"owner": {"login": owner}, "name": name, "default_branch": repo.default_branch}).to_string())
        }
        ("GET", p) if p == &format!("/repos/{}/{}/actions/workflows", owner, name) => {
            let workflows: Vec<_> = repo.workflows.values().cloned().collect();
            (200, serde_json::json!({"total_count": workflows.len(), "workflows": workflows}).to_string())
        }
        ("GET", p) if p.starts_with(&format!("/repos/{}/{}/actions/workflows/", owner, name)) => {
            let workflow_path = p.strip_prefix(&format!("/repos/{}/{}/actions/workflows/", owner, name)).unwrap();
            if let Some(wf) = repo.workflows.get(workflow_path) {
                (200, wf.to_string())
            } else {
                (404, r#"{"message":"Not Found"}"#.to_string())
            }
        }
        ("GET", p) if p == &format!("/repos/{}/{}/actions/runs", owner, name) => {
            (200, serde_json::json!({"total_count": repo.workflow_runs.len(), "workflow_runs": repo.workflow_runs}).to_string())
        }
        ("PUT", p) if p.starts_with(&format!("/repos/{}/{}/actions/secrets/", owner, name)) => {
            let secret_name = p.strip_prefix(&format!("/repos/{}/{}/actions/secrets/", owner, name)).unwrap();
            let value = body.as_ref().and_then(|b| b.get("encrypted_value").and_then(|v| v.as_str())).unwrap_or("").to_string();
            drop(repos_lock);
            repos.lock().unwrap().get_mut(&key).unwrap().secrets.insert(secret_name.to_string(), value);
            (201, r#"{} "#.to_string())
        }
        ("DELETE", p) if p.starts_with(&format!("/repos/{}/{}/actions/secrets/", owner, name)) => {
            drop(repos_lock);
            repos.lock().unwrap().get_mut(&key).unwrap().secrets.remove(p.strip_prefix(&format!("/repos/{}/{}/actions/secrets/", owner, name)).unwrap());
            (204, "".to_string())
        }
        ("PATCH", p) if p == &format!("/repos/{}/{}", owner, name) => {
            let new_branch = body.as_ref().and_then(|b| b.get("default_branch").and_then(|v| v.as_str())).unwrap_or("");
            drop(repos_lock);
            repos.lock().unwrap().get_mut(&key).unwrap().default_branch = new_branch.to_string();
            (200, serde_json::json!({"default_branch": new_branch}).to_string())
        }
        ("DELETE", p) if p == &format!("/repos/{}/{}", owner, name) => {
            drop(repos_lock);
            repos.lock().unwrap().remove(&key);
            (204, "".to_string())
        }
        _ => (404, r#"{"message":"Not Found"}"#.to_string()),
    }
}

/// ========================================================================
/// Faux SSH Server (in-process, capture commandes + fichiers)
/// ========================================================================

pub struct MockSshServer {
    _thread: Option<thread::JoinHandle<()>>,
    _stop: Arc<std::sync::atomic::AtomicBool>,
    port: u16,
    executed_commands: Arc<Mutex<Vec<String>>>,
    written_files: Arc<Mutex<HashMap<String, String>>>,
    command_responses: Arc<Mutex<HashMap<String, (i32, String, String)>>>,
}

impl MockSshServer {
    pub fn new() -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let executed_commands = Arc::new(Mutex::new(Vec::new()));
        let written_files = Arc::new(Mutex::new(HashMap::new()));
        let command_responses = Arc::new(Mutex::new(HashMap::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let thread_exec = executed_commands.clone();
        let thread_files = written_files.clone();
        let thread_responses = command_responses.clone();
        let thread_stop = stop.clone();
        let thread = thread::spawn(move || {
            loop {
                if thread_stop.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let exec = thread_exec.clone();
                        let files = thread_files.clone();
                        let responses = thread_responses.clone();
                        thread::spawn(move || {
                            let mut buf = [0u8; 8192];
                            let n = match stream.read(&mut buf) {
                                Ok(0) | Err(_) => return,
                                Ok(n) => n,
                            };
                            let text = match std::str::from_utf8(&buf[..n]) {
                                Ok(t) => t,
                                Err(_) => return,
                            };
                            let lines: Vec<&str> = text.lines().collect();
                            if lines.is_empty() {
                                return;
                            }
                            let cmd = lines[0];
                            exec.lock().unwrap().push(cmd.to_string());

                            if cmd.starts_with("cat > ") && cmd.contains("<<") {
                                let parts: Vec<&str> = cmd.split("cat > ").collect();
                                if parts.len() == 2 {
                                    let file_part =
                                        parts[1].split(" <<").next().unwrap_or("").trim();
                                    let content = lines[1..].join("\n");
                                    files.lock().unwrap().insert(file_part.to_string(), content);
                                }
                            }

                            let (exit_code, stdout, stderr) = responses
                                .lock()
                                .unwrap()
                                .get(cmd)
                                .cloned()
                                .unwrap_or((0, "".to_string(), "".to_string()));

                            let resp = format!(
                                "EXIT:{}\nSTDOUT:{}\nSTDERR:{}\n",
                                exit_code, stdout, stderr
                            );
                            let _ = stream.write_all(resp.as_bytes());
                        });
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Ok(Self {
            _thread: Some(thread),
            _stop: stop,
            port,
            executed_commands,
            written_files,
            command_responses,
        })
    }

    pub fn set_response(&self, command: &str, exit_code: i32, stdout: &str, stderr: &str) {
        self.command_responses.lock().unwrap().insert(
            command.to_string(),
            (exit_code, stdout.to_string(), stderr.to_string()),
        );
    }

    pub fn get_executed_commands(&self) -> Vec<String> {
        self.executed_commands.lock().unwrap().clone()
    }

    pub fn get_written_files(&self) -> HashMap<String, String> {
        self.written_files.lock().unwrap().clone()
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for MockSshServer {
    fn drop(&mut self) {
        self._stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// ========================================================================
/// Fake Docker script pour tests sans daemon (multi-platform)
/// ========================================================================

pub fn create_fake_docker_script(tmpdir: &Path, responses: FakeDockerResponses) -> PathBuf {
    if cfg!(target_os = "windows") {
        create_fake_docker_script_windows(tmpdir, responses)
    } else {
        create_fake_docker_script_unix(tmpdir, responses)
    }
}

fn create_fake_docker_script_unix(tmpdir: &Path, responses: FakeDockerResponses) -> PathBuf {
    let script = tmpdir.join("docker");
    let mut content = String::from(
        r##"#!/bin/sh
# Fake docker for testing

case "$1" in
    --version)
        echo "Docker version 20.10.0 (fake)"
        exit 0
        ;;
    info)
        exit 0
        ;;
    compose)
        shift
        compose_file=""
        project=""
        format=""
        while [ $# -gt 0 ]; do
            case "$1" in
                -f) compose_file="$2"; shift 2 ;;
                -p) project="$2"; shift 2 ;;
                --format) format="$2"; shift 2 ;;
                *) break ;;
            esac
        done
        subcmd="$1"
        case "$subcmd" in
            ps)
                if [ "$format" = "json" ]; then
                    echo '{"Service":"n8n","State":"running"}'
                    echo '{"Service":"db","State":"running"}'
                fi
                exit 0
                ;;
            config)
                exit 0
                ;;
            up)
                exit 0
                ;;
            down)
                exit 0
                ;;
            exec)
                cat > /dev/null
                if echo "$@" | grep -q "schema_migrations"; then
                    printf 'filename\n001_init.sql\n'
                elif echo "$@" | grep -q "CREATE TABLE"; then
                    exit 0
                elif echo "$@" | grep -q "CREATE ROLE"; then
                    exit 0
                elif echo "$@" | grep -q "CREATE DATABASE"; then
                    exit 0
                fi
                exit 0
                ;;
        esac
        exit 1
        ;;
    ps)
        if [ "$2" = "--format" ] && [ "$3" = "json" ]; then
            echo '{"Labels":{"com.docker.compose.project":"n8n-ws-test","com.docker.compose.service":"n8n"},"State":"running"}'
            echo '{"Labels":{"com.docker.compose.project":"n8n-ws-test","com.docker.compose.service":"db"},"State":"running"}'
        fi
        exit 0
        ;;
esac
exit 1
"##,
    );

    if !responses.ps_output.is_empty() {
        content = content.replace(
            r#"echo '{"Service":"n8n","State":"running"}'"#,
            &format!(r#"echo '{}'"#, responses.ps_output),
        );
    }
    if responses.exec_exit_code != 0 {
        content = content.replace(
            "exit 0\n                ;;\n            esac",
            &format!(
                "exit {}\n                ;;\n            esac",
                responses.exec_exit_code
            ),
        );
    }

    std::fs::write(&script, content).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();
    }

    script
}

fn create_fake_docker_script_windows(tmpdir: &Path, responses: FakeDockerResponses) -> PathBuf {
    let script = tmpdir.join("docker.cmd");
    let mut content = String::from(
        r#"@echo off
REM Fake docker for testing (Windows)

if "%~1"=="--version" (
    echo Docker version 20.10.0 (fake)
    exit /b 0
)
if "%~1"=="info" (
    exit /b 0
)
if "%~1"=="compose" (
    shift
    set compose_file=
    set project=
    set format=
    :parse_loop
    if "%~1"=="" goto :run_subcmd
    if "%~1"=="-f" (
        set compose_file=%~2
        shift
        shift
        goto :parse_loop
    )
    if "%~1"=="-p" (
        set project=%~2
        shift
        shift
        goto :parse_loop
    )
    if "%~1"=="--format" (
        set format=%~2
        shift
        shift
        goto :parse_loop
    )
    goto :parse_loop
    :run_subcmd
    set subcmd=%~1
    if "%subcmd%"=="ps" (
        if "%format%"=="json" (
            echo {"Service":"n8n","State":"running"}
            echo {"Service":"db","State":"running"}
        )
        exit /b 0
    )
    if "%subcmd%"=="config" (
        exit /b 0
    )
    if "%subcmd%"=="up" (
        exit /b 0
    )
    if "%subcmd%"=="down" (
        exit /b 0
    )
    if "%subcmd%"=="exec" (
        REM Read stdin (SQL) and discard
        for /f "delims=" %%a in ('more') do REM
        echo "%~*" | find "schema_migrations" >nul && (
            echo filename
            echo 001_init.sql
            exit /b 0
        )
        echo "%~*" | find "CREATE TABLE" >nul && exit /b 0
        echo "%~*" | find "CREATE ROLE" >nul && exit /b 0
        echo "%~*" | find "CREATE DATABASE" >nul && exit /b 0
        exit /b 0
    )
    exit /b 1
)
if "%~1"=="ps" (
    if "%~2"=="--format" if "%~3"=="json" (
        echo {"Labels":{"com.docker.compose.project":"n8n-ws-test","com.docker.compose.service":"n8n"},"State":"running"}
        echo {"Labels":{"com.docker.compose.project":"n8n-ws-test","com.docker.compose.service":"db"},"State":"running"}
    )
    exit /b 0
)
exit /b 1
"#,
    );

    if !responses.ps_output.is_empty() {
        content = content.replace(
            r#"echo {"Service":"n8n","State":"running"}"#,
            &format!(r#"echo {}"#, responses.ps_output),
        );
    }

    std::fs::write(&script, content).unwrap();
    script
}

pub struct FakeDockerResponses {
    pub ps_output: String,
    pub exec_exit_code: i32,
}

impl Default for FakeDockerResponses {
    fn default() -> Self {
        Self {
            ps_output: r#"{"Service":"n8n","State":"running"}"#.to_string(),
            exec_exit_code: 0,
        }
    }
}

/// Fake docker script avec support migrations pour tests d'idempotence
/// Utilise un fichier d'état pour simuler l'idempotence
pub fn create_fake_docker_script_with_migrations(
    tmpdir: &Path,
    migrations_applied: bool,
) -> PathBuf {
    if cfg!(target_os = "windows") {
        create_fake_docker_script_with_migrations_windows(tmpdir, migrations_applied)
    } else {
        create_fake_docker_script_with_migrations_unix(tmpdir, migrations_applied)
    }
}

fn create_fake_docker_script_with_migrations_unix(
    tmpdir: &Path,
    migrations_applied: bool,
) -> PathBuf {
    let script = tmpdir.join("docker-migrations");
    let state_file = tmpdir.join("migration_state.txt");

    // Initialize state file
    if migrations_applied {
        std::fs::write(&state_file, "applied").unwrap();
    } else {
        std::fs::write(&state_file, "none").unwrap();
    }

    let state_file_str = state_file.display().to_string();
    let mut content = String::from(
        r##"#!/bin/sh
# Fake docker for testing with migrations support

STATE_FILE="STATE_FILE_PLACEHOLDER"

case "$1" in
    --version)
        echo "Docker version 20.10.0 (fake)"
        exit 0
        ;;
    info)
        exit 0
        ;;
    compose)
        shift
        compose_file=""
        project=""
        format=""
        while [ $# -gt 0 ]; do
            case "$1" in
                -f) compose_file="$2"; shift 2 ;;
                -p) project="$2"; shift 2 ;;
                --format) format="$2"; shift 2 ;;
                *) break ;;
            esac
        done
        subcmd="$1"
        case "$subcmd" in
            ps)
                if [ "$format" = "json" ]; then
                    echo '{"Service":"n8n","State":"running"}'
                    echo '{"Service":"db","State":"running"}'
                fi
                exit 0
                ;;
            config)
                exit 0
                ;;
            up)
                exit 0
                ;;
            down)
                exit 0
                ;;
            exec)
                cat > /dev/null
                # Simulate migrations table
                if echo "$@" | grep -q "schema_migrations"; then
                    if [ "$(cat "$STATE_FILE" 2>/dev/null)" = "applied" ]; then
                        printf 'filename\n001_init.sql\n'
                    else
                        # Return empty (no migrations applied)
                        printf ''
                    fi
                    exit 0
                fi
                if echo "$@" | grep -q "CREATE TABLE"; then
                    # Mark as applied for next call
                    echo "applied" > "$STATE_FILE"
                    exit 0
                fi
                if echo "$@" | grep -q "CREATE ROLE"; then
                    exit 0
                fi
                if echo "$@" | grep -q "CREATE DATABASE"; then
                    exit 0
                fi
                exit 0
                ;;
        esac
        exit 1
        ;;
    ps)
        if [ "$2" = "--format" ] && [ "$3" = "json" ]; then
            echo '{"Labels":{"com.docker.compose.project":"n8n-ws-test","com.docker.compose.service":"n8n"},"State":"running"}'
            echo '{"Labels":{"com.docker.compose.project":"n8n-ws-test","com.docker.compose.service":"db"},"State":"running"}'
        fi
        exit 0
        ;;
esac
exit 1
"##,
    );

    content = content.replace("STATE_FILE_PLACEHOLDER", &state_file_str);

    std::fs::write(&script, content).unwrap();

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&script).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&script, perms).unwrap();
    }

    script
}

fn create_fake_docker_script_with_migrations_windows(
    tmpdir: &Path,
    migrations_applied: bool,
) -> PathBuf {
    let script = tmpdir.join("docker-migrations.cmd");
    let state_file = tmpdir.join("migration_state.txt");

    // Initialize state file
    if migrations_applied {
        std::fs::write(&state_file, "applied").unwrap();
    } else {
        std::fs::write(&state_file, "none").unwrap();
    }

    let state_file_str = state_file.display().to_string().replace("\\", "\\\\");
    let mut content = String::from(
        r#"@echo off
REM Fake docker for testing with migrations support (Windows)

set STATE_FILE=STATE_FILE_PLACEHOLDER

if "%~1"=="--version" (
    echo Docker version 20.10.0 (fake)
    exit /b 0
)
if "%~1"=="info" (
    exit /b 0
)
if "%~1"=="compose" (
    shift
    set compose_file=
    set project=
    set format=
    :parse_loop
    if "%~1"=="" goto :run_subcmd
    if "%~1"=="-f" (
        set compose_file=%~2
        shift
        shift
        goto :parse_loop
    )
    if "%~1"=="-p" (
        set project=%~2
        shift
        shift
        goto :parse_loop
    )
    if "%~1"=="--format" (
        set format=%~2
        shift
        shift
        goto :parse_loop
    )
    goto :parse_loop
    :run_subcmd
    set subcmd=%~1
    if "%subcmd%"=="ps" (
        if "%format%"=="json" (
            echo {"Service":"n8n","State":"running"}
            echo {"Service":"db","State":"running"}
        )
        exit /b 0
    )
    if "%subcmd%"=="config" (
        exit /b 0
    )
    if "%subcmd%"=="up" (
        exit /b 0
    )
    if "%subcmd%"=="down" (
        exit /b 0
    )
    if "%subcmd%"=="exec" (
        REM Read stdin (SQL) and discard
        for /f "delims=" %%a in ('more') do REM
        echo "%~*" | find "schema_migrations" >nul && (
            type "STATE_FILE_PLACEHOLDER" 2>nul | find "applied" >nul && (
                echo filename
                echo 001_init.sql
            ) || (
                REM Return empty (no migrations applied)
            )
            exit /b 0
        )
        echo "%~*" | find "CREATE TABLE" >nul && (
            echo applied > "STATE_FILE_PLACEHOLDER"
            exit /b 0
        )
        echo "%~*" | find "CREATE ROLE" >nul && exit /b 0
        echo "%~*" | find "CREATE DATABASE" >nul && exit /b 0
        exit /b 0
    )
    exit /b 1
)
if "%~1"=="ps" (
    if "%~2"=="--format" if "%~3"=="json" (
        echo {"Labels":{"com.docker.compose.project":"n8n-ws-test","com.docker.compose.service":"n8n"},"State":"running"}
        echo {"Labels":{"com.docker.compose.project":"n8n-ws-test","com.docker.compose.service":"db"},"State":"running"}
    )
    exit /b 0
)
exit /b 1
"#,
    );

    content = content.replace("STATE_FILE_PLACEHOLDER", &state_file_str);

    std::fs::write(&script, content).unwrap();
    script
}

/// ========================================================================
/// Test Manager Factory
/// ========================================================================

pub struct TestManager {
    pub manager: WorkspaceManager,
    pub store: ConfigStore,
    pub tmpdir: tempfile::TempDir,
    pub fake_docker_path: PathBuf,
    pub mock_n8n: Option<MockN8nServer>,
    pub mock_github: Option<MockGitHubServer>,
    pub mock_ssh: Option<MockSshServer>,
}

impl TestManager {
    pub fn new() -> std::io::Result<Self> {
        let tmpdir = tempfile::tempdir()?;
        let fake_docker = create_fake_docker_script(tmpdir.path(), FakeDockerResponses::default());

        let store = ConfigStore::new(tmpdir.path().join("launcher.db"));
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        store.save(&config).unwrap();

        let docker = DockerManager::new(fake_docker.to_str().unwrap());
        let manager = WorkspaceManager::new(&store, &docker);

        Ok(Self {
            manager,
            store,
            tmpdir,
            fake_docker_path: fake_docker,
            mock_n8n: None,
            mock_github: None,
            mock_ssh: None,
        })
    }

    pub fn with_mock_n8n(mut self) -> std::io::Result<Self> {
        self.mock_n8n = Some(MockN8nServer::new()?);
        Ok(self)
    }

    pub fn with_mock_github(mut self) -> std::io::Result<Self> {
        self.mock_github = Some(MockGitHubServer::new()?);
        Ok(self)
    }

    pub fn with_mock_ssh(mut self) -> std::io::Result<Self> {
        self.mock_ssh = Some(MockSshServer::new()?);
        Ok(self)
    }

    pub fn create_workspace(&self, name: &str, db_mode: DbMode) -> Workspace {
        let wdir = self.tmpdir.path().join("ws").join(name);
        std::fs::create_dir_all(&wdir).unwrap();
        let db = DbConfig::new(db_mode);
        self.manager
            .create(name, wdir, Some(db), None, None)
            .unwrap()
    }

    pub fn create_workspace_with_git(
        &self,
        name: &str,
        db_mode: DbMode,
        remote_url: &str,
    ) -> Workspace {
        let ws = self.create_workspace(name, db_mode);
        self.manager
            .git_init_workspace(&ws, Some(remote_url))
            .unwrap();
        self.manager.find(&ws.id).unwrap()
    }
}

/// ========================================================================
/// Helpers d'assertion
/// ========================================================================

pub fn assert_workspace_state(manager: &WorkspaceManager, ws_id: &str, expected: WorkspaceState) {
    let ws = manager.find(ws_id).unwrap();
    assert_eq!(
        ws.state, expected,
        "Workspace {}: expected {:?}, got {:?}",
        ws_id, expected, ws.state
    );
}

pub fn assert_git_remote_clean(ws: &Workspace, expected_url: &str) {
    let actual = crate::git::manager::git_remote_url(&ws.workflows_dir, None);
    assert_eq!(
        actual,
        Some(expected_url.to_string()),
        "Remote URL should not contain token"
    );
}

pub fn assert_compose_has_service(compose_path: &Path, service: &str) {
    let content = std::fs::read_to_string(compose_path).unwrap();
    assert!(
        content.contains(&format!("  {}:", service)),
        "Compose missing service: {}",
        service
    );
}

pub fn assert_compose_not_has_service(compose_path: &Path, service: &str) {
    let content = std::fs::read_to_string(compose_path).unwrap();
    assert!(
        !content.contains(&format!("  {}:", service)),
        "Compose should not have service: {}",
        service
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::DbMode;

    #[test]
    fn test_harness_creation() {
        let tm = TestManager::new().unwrap();
        let ws = tm.create_workspace("test", DbMode::NONE);
        assert_eq!(ws.name, "test");
        assert_eq!(ws.db.mode, DbMode::NONE);
    }

    #[test]
    fn test_mock_n8n_server() {
        let mock = MockN8nServer::new().unwrap();
        mock.set_route(
            "/api/v1/workflows",
            200,
            r#"{"data":[{"id":"w1","name":"Test"}]}"#,
        );

        let client = reqwest::blocking::Client::new();
        let resp = client.get(mock.url() + "/api/v1/workflows").send().unwrap();
        assert_eq!(resp.status(), 200);
        let body: serde_json::Value = resp.json().unwrap();
        assert_eq!(body["data"][0]["id"], "w1");
    }

    #[test]
    fn test_mock_github_server() {
        let mock = MockGitHubServer::new().unwrap();
        mock.create_repo("owner", "repo", "main");

        let client = reqwest::blocking::Client::new();
        let resp = client.get(mock.url() + "/repos/owner/repo").send().unwrap();
        assert_eq!(resp.status(), 200);
    }

    #[test]
    fn test_mock_ssh_server() {
        let mock = MockSshServer::new().unwrap();
        mock.set_response("echo hello", 0, "hello\n", "");

        let cmds = mock.get_executed_commands();
        assert!(cmds.is_empty());
    }

    #[test]
    fn test_fake_docker_script() {
        let tmpdir = tempfile::tempdir().unwrap();
        let script = create_fake_docker_script(tmpdir.path(), FakeDockerResponses::default());

        let output = Command::new(&script).arg("--version").output().unwrap();
        assert!(output.status.success());
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert!(stdout.contains("Docker version"));
    }
}
