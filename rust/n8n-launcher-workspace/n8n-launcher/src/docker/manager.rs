//! Docker manager: thin wrapper around `docker compose`.
//! Port de `src/n8n_launcher/docker/manager.py`.

use crate::core::models::Workspace;
use std::collections::HashMap;
use std::path::Path;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

/// Intervalle entre deux sondages du daemon Docker après une tentative de démarrage.
const DAEMON_POLL_INTERVAL: Duration = Duration::from_secs(2);

/// Délai maximal d'attente du daemon Docker après une tentative de démarrage.
pub const DAEMON_START_TIMEOUT: Duration = Duration::from_secs(120);

pub fn compose_project_name(workspace_id: &str) -> String {
    format!("n8n-ws-{}", workspace_id)
}

pub fn parse_compose_status(raw: &str) -> HashMap<String, String> {
    let mut services = HashMap::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        if let Ok(row) = serde_json::from_str::<serde_json::Value>(line)
            && let (Some(service), Some(state)) = (
                row.get("Service").and_then(|v| v.as_str()),
                row.get("State").and_then(|v| v.as_str()),
            )
        {
            services.insert(service.to_string(), state.to_string());
        }
    }
    services
}

pub fn parse_container_labels(raw: &serde_json::Value) -> HashMap<String, String> {
    if let Some(obj) = raw.as_object() {
        return obj
            .iter()
            .map(|(k, v)| (k.clone(), v.to_string().trim_matches('"').to_string()))
            .collect();
    }
    if let Some(text) = raw.as_str() {
        let text = text.trim();
        if text.is_empty() {
            return HashMap::new();
        }
        if text.starts_with('{')
            && let Ok(decoded) = serde_json::from_str::<serde_json::Value>(text)
            && let Some(obj) = decoded.as_object()
        {
            return obj
                .iter()
                .map(|(k, v)| (k.clone(), v.to_string().trim_matches('"').to_string()))
                .collect();
        }
        let mut labels = HashMap::new();
        for pair in text.split(',') {
            if let Some((key, value)) = pair.split_once('=') {
                let key = key.trim();
                if !key.is_empty() {
                    labels.insert(key.to_string(), value.trim().to_string());
                }
            }
        }
        return labels;
    }
    HashMap::new()
}

pub fn parse_container_states(raw: &str) -> HashMap<String, HashMap<String, String>> {
    let mut projects: HashMap<String, HashMap<String, String>> = HashMap::new();
    for line in raw.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(row) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let labels = match row.get("Labels") {
            Some(v) => parse_container_labels(v),
            None => HashMap::new(),
        };
        let project = match labels.get("com.docker.compose.project") {
            Some(p) => p.clone(),
            None => continue,
        };
        let service = match labels.get("com.docker.compose.service") {
            Some(s) => s.clone(),
            None => continue,
        };
        let state = row
            .get("State")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        projects.entry(project).or_default().insert(service, state);
    }
    projects
}

pub struct ComposeStatus {
    pub raw_output: String,
    pub returncode: i32,
}

pub struct DockerStatus {
    pub available: bool,
    pub message: String,
}

pub struct ExecResult {
    pub returncode: i32,
    pub stdout: String,
    pub stderr: String,
}

#[derive(Debug)]
pub struct DockerError(pub String);

impl std::fmt::Display for DockerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DockerError: {}", self.0)
    }
}

impl std::error::Error for DockerError {}

#[derive(Clone, Debug)]
pub struct DockerManager {
    pub command: String,
}

impl DockerManager {
    pub fn new(command: &str) -> Self {
        Self {
            command: command.to_string(),
        }
    }

    pub fn check_available(&self) -> DockerStatus {
        match Command::new(&self.command).arg("--version").output() {
            Ok(output) if output.status.success() => {
                let message = String::from_utf8_lossy(&output.stdout).to_string();
                DockerStatus {
                    available: true,
                    message,
                }
            }
            _ => DockerStatus {
                available: false,
                message: "Docker daemon not available".to_string(),
            },
        }
    }

    /// Vrai si le daemon Docker répond (`docker info` échoue si le socket
    /// n'est pas joignable). Un simple `docker --version` ne suffit pas : le CLI
    /// renvoie la version cliente sans jamais toucher au daemon, donc un daemon
    /// down passe ce check et échoue plus tard au `compose up`.
    pub fn is_daemon_ready(&self) -> bool {
        Command::new(&self.command)
            .args(["info"])
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false)
    }

    /// Démarre le daemon Docker s'il n'est pas déjà up : Docker Desktop via
    /// `open -a Docker` sur macOS, `systemctl start docker` sur Linux. Best
    /// effort : renvoie une erreur explicite si la plateforme est absente.
    pub fn start_daemon(&self) -> Result<(), String> {
        if self.is_daemon_ready() {
            return Ok(());
        }
        let spawn = if cfg!(target_os = "macos") {
            Command::new("open").args(["-a", "Docker"]).spawn()
        } else if cfg!(target_os = "linux") {
            Command::new("systemctl").args(["start", "docker"]).spawn()
        } else {
            return Err(
                "Automatic Docker daemon startup is not supported on this platform".to_string(),
            );
        };
        spawn.map_err(|e| format!("failed to launch the Docker daemon: {e}"))?;
        Ok(())
    }

    /// S'assure que le daemon Docker est démarré et joignable, en tentant un
    /// démarrage via `start_daemon` si nécessaire. Bloquant (sleep sur le thread
    /// appelant) : à appeler dans un `spawn_blocking`.
    pub fn ensure_daemon(&self, timeout: Duration) -> Result<(), String> {
        if self.is_daemon_ready() {
            return Ok(());
        }
        self.start_daemon()?;
        if wait_for_daemon(|| self.is_daemon_ready(), timeout, DAEMON_POLL_INTERVAL) {
            Ok(())
        } else {
            Err(format!(
                "Docker daemon did not become ready within {timeout:?} after launch attempt"
            ))
        }
    }

    pub fn status(
        &self,
        _workspace_id: &str,
        compose_path: &Path,
    ) -> std::io::Result<ComposeStatus> {
        let project = ""; // caller passes project via compose_path dir; simplified
        let _ = project;
        let output = Command::new(&self.command)
            .args(["compose", "-f"])
            .arg(compose_path)
            .args(["ps", "--format", "json"])
            .output()?;
        Ok(ComposeStatus {
            raw_output: String::from_utf8_lossy(&output.stdout).to_string(),
            returncode: output.status.code().unwrap_or(-1),
        })
    }

    /// Valide un fichier Compose en le résolvant (sans démarrer de conteneur).
    pub fn validate_compose(&self, compose_path: &Path) -> std::io::Result<()> {
        let output = Command::new(&self.command)
            .args(["compose", "-f"])
            .arg(compose_path)
            .args(["config", "--quiet"])
            .output()?;
        if !output.status.success() {
            return Err(std::io::Error::other(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ));
        }
        Ok(())
    }

    pub fn up(&self, workspace_id: &str, compose_path: &Path) -> std::io::Result<()> {
        let project = compose_project_name(workspace_id);
        let output = Command::new(&self.command)
            .args(["compose", "-p", &project, "-f"])
            .arg(compose_path)
            .arg("up")
            .arg("-d")
            .output()?;
        if !output.status.success() {
            return Err(std::io::Error::other(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ));
        }
        Ok(())
    }

    pub fn down(
        &self,
        workspace_id: &str,
        compose_path: &str,
        _remove_orphans: bool,
    ) -> std::io::Result<()> {
        let project = compose_project_name(workspace_id);
        let output = Command::new(&self.command)
            .args(["compose", "-p", &project, "-f", compose_path, "down"])
            .output()?;
        if !output.status.success() {
            return Err(std::io::Error::other(
                String::from_utf8_lossy(&output.stderr).to_string(),
            ));
        }
        Ok(())
    }

    pub fn list_project_states(&self) -> std::io::Result<HashMap<String, HashMap<String, String>>> {
        let output = Command::new(&self.command)
            .args(["ps", "--format", "json"])
            .output()?;
        if !output.status.success() {
            return Ok(HashMap::new());
        }
        let raw = String::from_utf8_lossy(&output.stdout).to_string();
        // docker ps --format json emits one object per line
        Ok(parse_container_states(&raw))
    }

    pub fn exec_psql(
        &self,
        workspace_id: &str,
        compose_path: &Path,
        database: &str,
        user: &str,
        _password: &str,
        stdin: &str,
    ) -> std::io::Result<ExecResult> {
        let project = compose_project_name(workspace_id);
        let mut child = Command::new(&self.command)
            .args(["compose", "-p", &project, "-f"])
            .arg(compose_path)
            .args([
                "exec",
                "-T",
                "db",
                "psql",
                "-U",
                user,
                "-d",
                database,
                "-v",
                "ON_ERROR_STOP=1",
            ])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()?;
        if let Some(mut stdin_handle) = child.stdin.take() {
            use std::io::Write;
            let _ = stdin_handle.write_all(stdin.as_bytes());
        }
        let output = child.wait_with_output()?;
        Ok(ExecResult {
            returncode: output.status.code().unwrap_or(-1),
            stdout: String::from_utf8_lossy(&output.stdout).to_string(),
            stderr: String::from_utf8_lossy(&output.stderr).to_string(),
        })
    }
}

/// Boucle bornée de sondage d'un service externe : vrai dès que `is_ready`
/// renvoie vrai, sinon faux à l'échéance (`timeout`). `interval` borne le
/// temps entre deux sondes.
fn wait_for_daemon(is_ready: impl Fn() -> bool, timeout: Duration, interval: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if is_ready() {
            return true;
        }
        thread::sleep(interval);
    }
    false
}

pub fn resolve_docker_command() -> String {
    #[cfg(target_os = "macos")]
    {
        let dirs = [
            "/opt/homebrew/bin",
            "/opt/homebrew/sbin",
            "/usr/local/bin",
            "/usr/local/sbin",
            "/Applications/Docker.app/Contents/Resources/bin",
        ];
        for d in dirs {
            let candidate = format!("{}/docker", d);
            if std::path::Path::new(&candidate).is_file() {
                return candidate;
            }
        }
    }
    if let Ok(path) = std::env::var("PATH") {
        for dir in path.split(':') {
            let candidate = format!("{}/docker", dir);
            if std::path::Path::new(&candidate).is_file() {
                return candidate;
            }
        }
    }
    "docker".to_string()
}

// silence unused import warning for Workspace
#[allow(dead_code)]
fn _use_workspace(_w: &Workspace) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_compose_project_name() {
        assert_eq!(compose_project_name("abc-123"), "n8n-ws-abc-123");
    }

    #[test]
    fn test_wait_for_daemon_returns_true_immediately_when_ready() {
        // is_ready vrai -> retour dès le premier tour de boucle, sans sleep.
        assert!(wait_for_daemon(
            || true,
            Duration::from_secs(30),
            Duration::from_millis(1)
        ));
    }

    #[test]
    fn test_wait_for_daemon_times_out_when_not_ready() {
        // is_ready faux + timeout nul -> boucle jamais exécutée -> false.
        assert!(!wait_for_daemon(
            || false,
            Duration::from_millis(0),
            Duration::from_millis(1)
        ));
    }

    #[test]
    fn test_parse_container_labels_objet_json() {
        // Forme 1 : objet JSON (Docker Engine classique).
        let raw = serde_json::json!({
            "com.docker.compose.project": "n8n-ws-1",
            "com.docker.compose.service": "n8n",
        });
        let labels = parse_container_labels(&raw);
        assert_eq!(
            labels.get("com.docker.compose.project").map(String::as_str),
            Some("n8n-ws-1")
        );
        assert_eq!(
            labels.get("com.docker.compose.service").map(String::as_str),
            Some("n8n")
        );
    }

    #[test]
    fn test_parse_container_labels_chaine_json() {
        // Forme 2 : chaîne contenant un objet JSON sérialisé.
        let raw = serde_json::json!(
            "{\"com.docker.compose.project\":\"n8n-ws-2\",\"com.docker.compose.service\":\"n8n\"}"
        );
        let labels = parse_container_labels(&raw);
        assert_eq!(
            labels.get("com.docker.compose.project").map(String::as_str),
            Some("n8n-ws-2")
        );
        assert_eq!(
            labels.get("com.docker.compose.service").map(String::as_str),
            Some("n8n")
        );
    }

    #[test]
    fn test_parse_container_labels_chaine_plate() {
        // Forme 3 : chaîne plate `k=v,k=v` émise par Compose 2.35 sur Docker
        // Desktop. Le test est OS-indépendant : il tourne sur les deux OS de
        // la matrice d'intégration.
        let raw =
            serde_json::json!("com.docker.compose.project=n8n-ws-3,com.docker.compose.service=n8n");
        let labels = parse_container_labels(&raw);
        assert_eq!(
            labels.get("com.docker.compose.project").map(String::as_str),
            Some("n8n-ws-3")
        );
        assert_eq!(labels.len(), 2);
    }

    #[test]
    fn test_parse_container_labels_vide() {
        assert!(parse_container_labels(&serde_json::json!("")).is_empty());
        assert!(parse_container_labels(&serde_json::json!(null)).is_empty());
    }
}
