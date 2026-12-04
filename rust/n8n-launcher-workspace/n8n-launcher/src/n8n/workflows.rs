//! SyncRunner: import/export workflows.
//! Port de `src/n8n_launcher/n8n/workflows.rs`.

use crate::n8n::api::N8nApiClient;
use crate::n8n::exports::{
    EXPORT_NAME_RE, JSON_RECURSION_LIMIT, create_payload, export_filename, parse_json_limited,
};
use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

/// Contrôle la façon dont la synchronisation traite les workflows distants et locaux.
#[derive(Debug, Clone, Copy)]
pub struct SyncPolicy {
    /// Quand vrai, on ne récupère que depuis le distant (pas d'export local → distant).
    pub pull_remote_only: bool,
    /// Quand vrai, on supprime les orphelins locaux pendant l'export.
    pub delete_orphans: bool,
}

impl Default for SyncPolicy {
    fn default() -> Self {
        Self {
            pull_remote_only: true,
            delete_orphans: false,
        }
    }
}

/// Comptes des workflows tirés, poussés et ignorés par une passe de synchronisation.
#[derive(Debug, Clone, Copy, Default)]
pub struct SyncReport {
    pub pulled: u32,
    pub pushed: u32,
    pub skipped: u32,
}

/// Synchronisation bidirectionnelle optionnelle et périodique avec un dossier de workspace.
pub struct SyncRunner {
    api: N8nApiClient,
    workflows_dir: PathBuf,
    _policy: SyncPolicy,
    stop: Arc<AtomicBool>,
    thread: Option<thread::JoinHandle<()>>,
}

impl SyncRunner {
    /// Crée un nouveau runner pour *api* et *workflows_dir*.
    pub fn new(api: N8nApiClient, workflows_dir: PathBuf) -> Self {
        Self {
            api,
            workflows_dir,
            _policy: SyncPolicy::default(),
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }

    /// Crée un runner avec une politique explicite.
    pub fn with_policy(api: N8nApiClient, workflows_dir: PathBuf, policy: SyncPolicy) -> Self {
        Self {
            api,
            workflows_dir,
            _policy: policy,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        }
    }

    /// Démarre la boucle de synchro en arrière-plan (sans effet si déjà en cours).
    pub fn start(&mut self) {
        if self.is_running() {
            return;
        }
        self.stop.store(false, Ordering::SeqCst);
        let api = self.api.clone();
        let workflows_dir = self.workflows_dir.clone();
        let stop = self.stop.clone();
        let interval = std::time::Duration::from_secs(10);
        self.thread = Some(thread::spawn(move || {
            while !stop.load(Ordering::SeqCst) {
                let _ = sync_once_inner(&api, &workflows_dir);
                thread::sleep(interval);
            }
        }));
    }

    /// Signale l'arrêt du thread de synchro et attend sa fin.
    pub fn stop(&mut self) -> Result<(), String> {
        self.stop.store(true, Ordering::SeqCst);
        if let Some(thread) = self.thread.take() {
            thread
                .join()
                .map_err(|_| "erreur de jointure du thread de synchro".to_string())?;
        }
        Ok(())
    }

    /// Retourne True tant que le thread de synchro est vivant.
    pub fn is_running(&self) -> bool {
        self.thread.as_ref().is_some_and(|t| !t.is_finished())
    }

    /// Tire chaque workflow distant qui n'est pas encore exporté localement.
    pub fn sync_once(&self) -> Result<SyncReport, String> {
        sync_once_inner(&self.api, &self.workflows_dir)
    }

    /// Rafraîchit chaque workflow depuis n8n et supprime les exports locaux obsolètes.
    pub fn export_all(&self, mirror: Option<&Path>) -> Result<SyncReport, String> {
        export_all(
            &self.api,
            &self.workflows_dir,
            mirror.map(|p| p.to_path_buf()).as_ref(),
        )
    }

    /// Crée dans n8n chaque workflow JSON présent dans le dossier du workspace.
    pub fn import_all(&self) -> Result<SyncReport, String> {
        import_all(&self.api, &self.workflows_dir)
    }
}

/// Tire chaque workflow distant qui n'est pas encore exporté localement.
fn sync_once_inner(api: &N8nApiClient, workflows_dir: &PathBuf) -> Result<SyncReport, String> {
    let _ = fs::create_dir_all(workflows_dir);
    let mut pulled = 0u32;
    let mut skipped = 0u32;
    let workflows = api.list_workflows().map_err(|e| e.to_string())?;
    for workflow in &workflows {
        let workflow_id = id_string(workflow.get("id"));
        if workflow_id.is_empty() {
            skipped += 1;
            continue;
        }
        let name = workflow
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&workflow_id)
            .to_string();
        let filename = export_filename(&name, &workflow_id);
        let target = workflows_dir.join(&filename);
        if target.exists() {
            skipped += 1;
            continue;
        }
        let detail = api.get_workflow(&workflow_id).map_err(|e| e.to_string())?;
        let body = to_sorted_string(&detail);
        let _ = fs::write(&target, body);
        pulled += 1;
    }
    Ok(SyncReport {
        pulled,
        pushed: 0,
        skipped,
    })
}

/// Rafraîchit chaque workflow depuis n8n et supprime les exports locaux obsolètes.
pub fn export_all(
    api: &N8nApiClient,
    workflows_dir: &PathBuf,
    mirror: Option<&PathBuf>,
) -> Result<SyncReport, String> {
    let _ = fs::create_dir_all(workflows_dir);
    let workflows = api.list_workflows().map_err(|e| e.to_string())?;
    let mut exported: HashSet<String> = HashSet::new();
    let mut live_mirror: Option<HashSet<String>> = if mirror.is_some() {
        Some(HashSet::new())
    } else {
        None
    };
    let mut pulled = 0u32;
    for workflow in &workflows {
        let workflow_id = id_string(workflow.get("id"));
        if workflow_id.is_empty() {
            continue;
        }
        let name = workflow
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or(&workflow_id);
        let filename = export_filename(name, &workflow_id);
        let body_val = api.get_workflow(&workflow_id).map_err(|e| e.to_string())?;
        let body = to_sorted_string(&body_val);
        let _ = fs::write(workflows_dir.join(&filename), &body);
        exported.insert(filename.clone());
        if let Some(mirror_dir) = mirror {
            let _ = fs::create_dir_all(mirror_dir);
            let _ = fs::write(mirror_dir.join(&filename), &body);
            if let Some(live) = live_mirror.as_mut() {
                live.insert(filename.clone());
            }
        }
        pulled += 1;
    }
    // prune stale in workflows_dir
    if let Ok(entries) = fs::read_dir(workflows_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if exported.contains(&name) {
                continue;
            }
            if !EXPORT_NAME_RE.is_match(&name) {
                continue;
            }
            let _ = fs::remove_file(&path);
        }
    }
    // clean mirror
    if let Some(mirror_dir) = mirror
        && let Some(live) = &live_mirror
        && let Ok(entries) = fs::read_dir(mirror_dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            if live.contains(&name) {
                continue;
            }
            if !EXPORT_NAME_RE.is_match(&name) {
                continue;
            }
            let _ = fs::remove_file(&path);
        }
    }
    Ok(SyncReport {
        pulled,
        pushed: 0,
        skipped: 0,
    })
}

/// Crée dans n8n chaque workflow JSON présent dans le dossier du workspace.
pub fn import_all(api: &N8nApiClient, workflows_dir: &PathBuf) -> Result<SyncReport, String> {
    let existing = api.list_workflows().map_err(|e| e.to_string())?;
    let mut existing_ids: HashSet<String> = HashSet::new();
    for item in &existing {
        let id = id_string(item.get("id"));
        if !id.is_empty() {
            existing_ids.insert(id);
        }
    }
    let mut existing_names: HashSet<String> = HashSet::new();
    for item in &existing {
        if let Some(name) = item.get("name").and_then(|v| v.as_str()) {
            existing_names.insert(name.to_string());
        }
    }

    let mut paths: Vec<PathBuf> = Vec::new();
    if let Ok(rd) = fs::read_dir(workflows_dir) {
        for entry in rd.flatten() {
            let path = entry.path();
            if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("json") {
                paths.push(path);
            }
        }
    }
    paths.sort();

    let mut pushed = 0u32;
    let mut skipped = 0u32;
    for path in paths {
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        let export_id = _export_id(stem);
        if !export_id.is_empty() && existing_ids.contains(&export_id) {
            skipped += 1;
            continue;
        }
        let text = match fs::read_to_string(&path) {
            Ok(t) => t,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        let workflow: Value = match parse_json_limited(&text, JSON_RECURSION_LIMIT) {
            Ok(v) => v,
            Err(_) => {
                skipped += 1;
                continue;
            }
        };
        if !workflow.is_object() {
            skipped += 1;
            continue;
        }
        if workflow.get("nodes").is_none() {
            skipped += 1;
            continue;
        }
        let name = workflow
            .get("name")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        if !name.is_empty() && existing_names.contains(&name) {
            skipped += 1;
            continue;
        }
        let payload = create_payload(&workflow);
        api.create_workflow(&payload).map_err(|e| e.to_string())?;
        pushed += 1;
    }
    Ok(SyncReport {
        pulled: 0,
        pushed,
        skipped,
    })
}

/// Extrait l'id n8n porté par le nom d'un fichier d'export.
fn _export_id(stem: &str) -> String {
    stem.rsplit('-').next().unwrap_or(stem).to_string()
}

fn id_string(v: Option<&Value>) -> String {
    match v {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string().trim_matches('"').to_string(),
    }
}

/// Sérialise une valeur JSON de manière déterministe (clés triées).
fn to_sorted_string(value: &Value) -> String {
    // Use serde_json pretty with sorted keys by converting maps to BTreeMap via
    // a recursive canonicalization.
    let canonical = canonicalize(value);
    serde_json::to_string_pretty(&canonical).unwrap_or_default() + "\n"
}

fn canonicalize(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            let mut out = serde_json::Map::new();
            for k in keys {
                if let Some(v) = map.get(k) {
                    out.insert(k.clone(), canonicalize(v));
                }
            }
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.iter().map(canonicalize).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::n8n::exports::WORKFLOW_KEYS;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// Faux serveur HTTP n8n minimal : répond 200 avec le corps associé à chaque
    /// chemin enregistré, 404 sinon. Accepte plusieurs connexions séquentielles.
    struct MockServer {
        _thread: Option<std::thread::JoinHandle<()>>,
        _stop: Arc<AtomicBool>,
        port: u16,
    }

    impl MockServer {
        fn new(routes: HashMap<String, String>) -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            listener.set_nonblocking(true).unwrap();
            let routes = Arc::new(Mutex::new(routes));
            let stop = Arc::new(AtomicBool::new(false));
            let thread = {
                let routes = routes.clone();
                let stop = stop.clone();
                std::thread::spawn(move || {
                    loop {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        match listener.accept() {
                            Ok((mut stream, _)) => {
                                let _ = stream.set_nonblocking(false);
                                let routes = routes.clone();
                                std::thread::spawn(move || {
                                    let mut buf = [0u8; 4096];
                                    let _ = stream.read(&mut buf);
                                    let path = std::str::from_utf8(&buf)
                                        .ok()
                                        .and_then(|s| s.lines().next())
                                        .and_then(|l| l.split_whitespace().nth(1))
                                        .unwrap_or("/");
                                    let body =
                                        routes.lock().unwrap().get(path).cloned().unwrap_or_else(
                                            || "{\"error\":\"not found\"}".to_string(),
                                        );
                                    let status = if routes.lock().unwrap().contains_key(path) {
                                        "200 OK"
                                    } else {
                                        "404 Not Found"
                                    };
                                    let resp = format!(
                                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                        body.len(),
                                        body
                                    );
                                    let _ = stream.write_all(resp.as_bytes());
                                });
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(10));
                            }
                            Err(_) => break,
                        }
                    }
                })
            };
            Self {
                _thread: Some(thread),
                _stop: stop,
                port,
            }
        }

        fn url(&self) -> String {
            format!("http://127.0.0.1:{}", self.port)
        }
    }

    impl Drop for MockServer {
        fn drop(&mut self) {
            self._stop.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn test_sync_policy_default() {
        let p = SyncPolicy::default();
        assert!(p.pull_remote_only);
        assert!(!p.delete_orphans);
    }

    #[test]
    fn test_sync_report_default() {
        let r = SyncReport::default();
        assert_eq!(r.pulled, 0);
        assert_eq!(r.pushed, 0);
        assert_eq!(r.skipped, 0);
    }

    #[test]
    fn test_export_id() {
        assert_eq!(_export_id("Meteo-42"), "42");
        assert_eq!(_export_id("simple"), "simple");
    }

    #[test]
    fn test_id_string() {
        assert_eq!(id_string(Some(&Value::String("abc".to_string()))), "abc");
        assert_eq!(id_string(Some(&Value::Number(42.into()))), "42");
        assert_eq!(id_string(Some(&Value::Null)), "");
        assert_eq!(id_string(None), "");
        assert_eq!(id_string(Some(&Value::Bool(true))), "true");
    }

    #[test]
    fn test_canonicalize_and_to_sorted_string() {
        let obj = serde_json::json!({"b": 2, "a": 1, "c": {"d": 4, "e": 3}});
        let s = to_sorted_string(&obj);
        assert!(s.contains("\"a\": 1"));
        assert!(s.contains("\"b\": 2"));
        // 'a' doit apparaître avant 'b' avant 'c'.
        let a_pos = s.find("\"a\"").unwrap();
        let b_pos = s.find("\"b\"").unwrap();
        let c_pos = s.find("\"c\"").unwrap();
        assert!(a_pos < b_pos && b_pos < c_pos);
    }

    #[test]
    fn test_sync_runner_new_and_stop() {
        let dir = tempfile::tempdir().unwrap();
        let client = N8nApiClient::new("http://127.0.0.1:1", "key", 1).unwrap();
        let mut runner = SyncRunner::new(client, dir.path().to_path_buf());
        assert!(!runner.is_running());
        runner.start();
        assert!(runner.is_running());
        runner.stop().unwrap();
        assert!(!runner.is_running());
    }

    #[test]
    fn test_sync_runner_with_policy() {
        let dir = tempfile::tempdir().unwrap();
        let client = N8nApiClient::new("http://127.0.0.1:1", "key", 1).unwrap();
        let policy = SyncPolicy {
            pull_remote_only: false,
            delete_orphans: true,
        };
        let mut runner = SyncRunner::with_policy(client, dir.path().to_path_buf(), policy);
        assert!(!runner.is_running());
        runner.stop().unwrap();
    }

    #[test]
    fn test_sync_once_with_fake_server() {
        let server = MockServer::new(HashMap::from([
            (
                "/workflows".to_string(),
                r#"{"data":[{"id":"w1","name":"W1"}]}"#.to_string(),
            ),
            (
                "/workflows/w1".to_string(),
                r#"{"id":"w1","name":"W1","nodes":[{"type":"n1"}]}"#.to_string(),
            ),
        ]));
        let client = N8nApiClient::new(&server.url(), "key", 5).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.sync_once().unwrap();
        assert_eq!(report.pulled, 1);
        assert_eq!(report.skipped, 0);
        let file = dir.path().join("W1-w1.json");
        assert!(file.exists());
    }

    #[test]
    fn test_sync_once_skips_existing() {
        let server = MockServer::new(HashMap::from([
            (
                "/workflows".to_string(),
                r#"{"data":[{"id":"w1","name":"W1"}]}"#.to_string(),
            ),
            (
                "/workflows/w1".to_string(),
                r#"{"id":"w1","name":"W1","nodes":[{"type":"n1"}]}"#.to_string(),
            ),
        ]));
        let client = N8nApiClient::new(&server.url(), "key", 5).unwrap();
        let dir = tempfile::tempdir().unwrap();
        // Pré-créer le fichier d'export pour forcer le skip.
        std::fs::write(dir.path().join("W1-w1.json"), "{}").unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.sync_once().unwrap();
        assert_eq!(report.skipped, 1);
        assert_eq!(report.pulled, 0);
    }

    #[test]
    fn test_export_all_writes_and_mirror() {
        let server = MockServer::new(HashMap::from([
            (
                "/workflows".to_string(),
                r#"{"data":[{"id":"w1","name":"W1"}]}"#.to_string(),
            ),
            (
                "/workflows/w1".to_string(),
                r#"{"id":"w1","name":"W1","nodes":[{"type":"n1"}]}"#.to_string(),
            ),
        ]));
        let client = N8nApiClient::new(&server.url(), "key", 5).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let mirror = dir.path().join("mirror");
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.export_all(Some(&mirror)).unwrap();
        assert_eq!(report.pulled, 1);
        assert!(dir.path().join("W1-w1.json").exists());
        assert!(mirror.join("W1-w1.json").exists());
    }

    #[test]
    fn test_export_all_prunes_stale() {
        let server = MockServer::new(HashMap::from([(
            "/workflows".to_string(),
            r#"{"data":[]}"#.to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "key", 5).unwrap();
        let dir = tempfile::tempdir().unwrap();
        // Fichier obsolète qui correspond au pattern d'export.
        std::fs::write(dir.path().join("Old-999.json"), "{}").unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.export_all(None).unwrap();
        assert_eq!(report.pulled, 0);
        assert!(!dir.path().join("Old-999.json").exists());
    }

    #[test]
    fn test_import_all_creates_workflows() {
        let server = MockServer::new(HashMap::from([
            ("/workflows".to_string(), r#"{"data":[]}"#.to_string()),
            ("/workflows".to_string(), r#"{"data":[]}"#.to_string()),
        ]));
        let client = N8nApiClient::new(&server.url(), "key", 5).unwrap();
        let dir = tempfile::tempdir().unwrap();
        // Créer un fichier JSON valide avec nodes.
        std::fs::write(
            dir.path().join("Import-777.json"),
            r#"{"name":"Import","nodes":[{"type":"n1"}],"id":"777"}"#,
        )
        .unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.import_all().unwrap();
        assert_eq!(report.pushed, 1);
    }

    #[test]
    fn test_import_all_skips_missing_nodes() {
        let server = MockServer::new(HashMap::from([(
            "/workflows".to_string(),
            r#"{"data":[]}"#.to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "key", 5).unwrap();
        let dir = tempfile::tempdir().unwrap();
        // JSON sans champ "nodes" -> doit être skipped.
        std::fs::write(dir.path().join("NoNodes-1.json"), r#"{"name":"NoNodes"}"#).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.import_all().unwrap();
        assert_eq!(report.skipped, 1);
        assert_eq!(report.pushed, 0);
    }

    #[test]
    fn test_sync_once_network_error() {
        let client = N8nApiClient::new("http://127.0.0.1:1", "key", 1).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        assert!(runner.sync_once().is_err());
    }

    // =========================================================================
    // StatefulMockN8n : faux n8n en mémoire pour les tests de round-trip
    // export ↔ import.
    //
    // Il stocke les workflows, répond à GET /workflows et GET /workflows/:id,
    // accepte POST /workflows en validant le whitelist WORKFLOW_KEYS (schéma
    // n8n `additionalProperties: false`), et capture chaque corps POST pour
    // assertions. Un seul mock suffit pour simuler une instance n8n distante.
    // =========================================================================

    /// Requête HTTP capturée (méthode, chemin, corps JSON).
    #[derive(Clone, Debug)]
    struct CapturedRequest {
        method: String,
        path: String,
        body: Value,
    }

    /// Faux serveur n8n stateful en mémoire.
    struct StatefulMockN8n {
        _thread: Option<std::thread::JoinHandle<()>>,
        _stop: Arc<AtomicBool>,
        port: u16,
        workflows: Arc<Mutex<HashMap<String, Value>>>,
        posts: Arc<Mutex<Vec<CapturedRequest>>>,
        next_id: Arc<AtomicU64>,
    }

    impl StatefulMockN8n {
        fn new() -> std::io::Result<Self> {
            let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
            let port = listener.local_addr()?.port();
            listener.set_nonblocking(true)?;
            let workflows = Arc::new(Mutex::new(HashMap::new()));
            let posts = Arc::new(Mutex::new(Vec::new()));
            let stop = Arc::new(AtomicBool::new(false));
            let next_id = Arc::new(AtomicU64::new(1));

            let thread_workflows = workflows.clone();
            let thread_posts = posts.clone();
            let thread_stop = stop.clone();
            let thread_next_id = next_id.clone();
            let thread = std::thread::spawn(move || {
                loop {
                    if thread_stop.load(Ordering::SeqCst) {
                        break;
                    }
                    match listener.accept() {
                        Ok((mut stream, _)) => {
                            let _ = stream.set_nonblocking(false);
                            let workflows = thread_workflows.clone();
                            let posts = thread_posts.clone();
                            let next_id = thread_next_id.clone();
                            std::thread::spawn(move || {
                                let mut buf = [0u8; 8192];
                                let n = match stream.read(&mut buf) {
                                    Ok(0) | Err(_) => return,
                                    Ok(n) => n,
                                };
                                let text = match std::str::from_utf8(&buf[..n]) {
                                    Ok(t) => t,
                                    Err(_) => return,
                                };
                                let Some((method, path, body_str)) =
                                    parse_http_request(text)
                                else {
                                    let _ = stream.write_all(
                                        b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n",
                                    );
                                    return;
                                };

                                let (status, body) = handle_request(
                                    &method,
                                    &path,
                                    &body_str,
                                    &workflows,
                                    &posts,
                                    &next_id,
                                );
                                let resp = format!(
                                    "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                    body.len(),
                                    body
                                );
                                let _ = stream.write_all(resp.as_bytes());
                            });
                        }
                        Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        Err(_) => break,
                    }
                }
            });

            Ok(Self {
                _thread: Some(thread),
                _stop: stop,
                port,
                workflows,
                posts,
                next_id,
            })
        }

        fn url(&self) -> String {
            format!("http://127.0.0.1:{}", self.port)
        }

        fn workflow_count(&self) -> usize {
            self.workflows.lock().unwrap().len()
        }

        fn received_posts(&self) -> Vec<CapturedRequest> {
            self.posts.lock().unwrap().clone()
        }

        fn clear_posts(&self) {
            self.posts.lock().unwrap().clear();
        }
    }

    impl Drop for StatefulMockN8n {
        fn drop(&mut self) {
            self._stop.store(true, Ordering::SeqCst);
        }
    }

    /// Extrait (méthode, chemin, corps) d'une requête HTTP brute.
    fn parse_http_request(text: &str) -> Option<(String, String, String)> {
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text, ""));
        let mut lines = head.lines();
        let request_line = lines.next()?;
        let parts: Vec<&str> = request_line.split_whitespace().collect();
        if parts.len() < 2 {
            return None;
        }
        Some((parts[0].to_string(), parts[1].to_string(), body.to_string()))
    }

    /// Traite une requête et retourne (status_line, corps JSON).
    fn handle_request(
        method: &str,
        path: &str,
        body: &str,
        workflows: &Arc<Mutex<HashMap<String, Value>>>,
        posts: &Arc<Mutex<Vec<CapturedRequest>>>,
        next_id: &Arc<AtomicU64>,
    ) -> (String, String) {
        match method {
            "GET" => {
                if path == "/workflows" {
                    let list: Vec<Value> = workflows
                        .lock()
                        .unwrap()
                        .values()
                        .map(|w| {
                            serde_json::json!({
                                "id": w.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                                "name": w.get("name").and_then(|v| v.as_str()).unwrap_or(""),
                            })
                        })
                        .collect();
                    (
                        "200 OK".to_string(),
                        serde_json::to_string(&serde_json::json!({"data": list}))
                            .unwrap(),
                    )
                } else if let Some(rest) = path.strip_prefix("/workflows/") {
                    let id = rest.split('/').next().unwrap_or(rest);
                    let wf = workflows.lock().unwrap().get(id).cloned();
                    match wf {
                        Some(w) => ("200 OK".to_string(), serde_json::to_string(&w).unwrap()),
                        None => (
                            "404 Not Found".to_string(),
                            r#"{"error":"not found"}"#.to_string(),
                        ),
                    }
                } else {
                    (
                        "404 Not Found".to_string(),
                        r#"{"error":"not found"}"#.to_string(),
                    )
                }
            }
            "POST" if path == "/workflows" => {
                let payload: Value = serde_json::from_str(body).unwrap_or(Value::Null);
                // Capture du corps pour assertions (même en cas d'erreur).
                let _ = posts.lock().unwrap().push(CapturedRequest {
                    method: "POST".to_string(),
                    path: path.to_string(),
                    body: payload.clone(),
                });

                // Validation du whitelist : schéma n8n additionalProperties: false.
                if let Some(obj) = payload.as_object() {
                    for key in obj.keys() {
                        if !WORKFLOW_KEYS.contains(&key.as_str()) {
                            return (
                                "400 Bad Request".to_string(),
                                format!(
                                    r#"{{"error":"champ interdit '{key}'"}}"#,
                                ),
                            );
                        }
                    }
                }

                let id = format!("w{}", next_id.fetch_add(1, Ordering::SeqCst));
                let mut workflow = payload;
                if let Some(obj) = workflow.as_object_mut() {
                    obj.insert("id".to_string(), Value::String(id.clone()));
                    if obj.get("name").is_none() {
                        obj.insert(
                            "name".to_string(),
                            Value::String(format!("Workflow {id}")),
                        );
                    }
                }
                workflows.lock().unwrap().insert(id.clone(), workflow.clone());

                let name = workflow
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                (
                    "200 OK".to_string(),
                    serde_json::to_string(&serde_json::json!({"id": id, "name": name}))
                        .unwrap(),
                )
            }
            _ => (
                "404 Not Found".to_string(),
                r#"{"error":"not found"}"#.to_string(),
            ),
        }
    }

    // =========================================================================
    // Tests de round-trip export ↔ import (exigence : nom préservé, pas
    // d'édition inutile, workflows prêts à travailler).
    // =========================================================================

    /// Construit un export de workflow valide avec nom et champs serveur.
    fn fixture_workflow(id: &str, name: &str) -> Value {
        serde_json::json!({
            "id": id,
            "name": name,
            "nodes": [{"type": "n8n-nodes-base.manualTrigger", "name": "Start"}],
            "connections": {},
            "settings": {},
            "description": "champ serveur à supprimer",
            "active": true,
            "triggerCount": 3,
            "shared": false,
        })
    }

    #[test]
    fn test_export_then_import_preserves_name_and_strips_server_fields() {
        // Instance source : 2 workflows avec noms et champs serveur.
        let source = StatefulMockN8n::new().unwrap();
        source.workflows.lock().unwrap().insert(
            "w1".to_string(),
            fixture_workflow("w1", "Mon Workflow !"),
        );
        source.workflows.lock().unwrap().insert(
            "w2".to_string(),
            fixture_workflow("w2", "Simple Workflow"),
        );

        // --- EXPORT vers un dossier local ---
        let dir = tempfile::tempdir().unwrap();
        let client = N8nApiClient::new(&source.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.export_all(None).unwrap();
        assert_eq!(report.pulled, 2);
        assert_eq!(report.pushed, 0);
        assert_eq!(report.skipped, 0);

        let f1 = dir.path().join(export_filename("Mon Workflow !", "w1"));
        let f2 = dir.path().join(export_filename("Simple Workflow", "w2"));
        assert!(f1.exists(), "fichier exporté pour w1");
        assert!(f2.exists(), "fichier exporté pour w2");

        // --- IMPORT dans une instance n8n vide (round-trip) ---
        let target = StatefulMockN8n::new().unwrap();
        let client2 = N8nApiClient::new(&target.url(), "key", 5).unwrap();
        let runner2 = SyncRunner::new(client2, dir.path().to_path_buf());
        let report2 = runner2.import_all().unwrap();
        assert_eq!(
            report2.pushed, 2,
            "les deux workflows doivent être créés à l'import"
        );
        assert_eq!(report2.skipped, 0);
        assert_eq!(target.workflow_count(), 2);

        // Le nom doit rester exactement le même.
        let wfs = target.workflows.lock().unwrap();
        let imported_w1 = wfs
            .values()
            .find(|w| w.get("id").and_then(|v| v.as_str()) == Some("w1"))
            .expect("w1 doit être présent après l'import");
        assert_eq!(
            imported_w1.get("name").and_then(|v| v.as_str()),
            Some("Mon Workflow !"),
            "le nom doit être préservé à l'identique"
        );

        // Aucun champ serveur ne doit avoir traversé le POST.
        let posts = target.received_posts();
        assert_eq!(posts.len(), 2, "exactement deux POST de création");
        for post in &posts {
            let body = &post.body;
            assert!(
                body.get("description").is_none(),
                "description (champ serveur) ne doit pas être présent dans le POST"
            );
            assert!(
                body.get("active").is_none(),
                "active (champ serveur) ne doit pas être présent dans le POST"
            );
            assert!(
                body.get("triggerCount").is_none(),
                "triggerCount (champ serveur) ne doit pas être présent dans le POST"
            );
            assert!(
                body.get("shared").is_none(),
                "shared (champ serveur) ne doit pas être présent dans le POST"
            );
            assert!(
                body.get("settings").is_some(),
                "settings doit être présent (ajouté par défaut si absent)"
            );
            // Toutes les clés envoyées doivent appartenir au whitelist.
            if let Some(obj) = body.as_object() {
                for key in obj.keys() {
                    assert!(
                        WORKFLOW_KEYS.contains(&key.as_str()),
                        "clé non whitelistée envoyée à n8n : {key}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_import_skips_when_id_already_exists() {
        // n8n contient déjà un workflow avec cet id.
        let target = StatefulMockN8n::new().unwrap();
        target.workflows.lock().unwrap().insert(
            "w1".to_string(),
            serde_json::json!({"id": "w1", "name": "Ancien Nom", "nodes": []}),
        );

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Mon Workflow-w1.json"),
            serde_json::to_string(&fixture_workflow("w1", "Mon Workflow")).unwrap(),
        )
        .unwrap();

        let client = N8nApiClient::new(&target.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.import_all().unwrap();

        assert_eq!(report.pushed, 0, "pas de création : id déjà présent");
        assert_eq!(report.skipped, 1, "le workflow est skipped");
        assert_eq!(target.workflow_count(), 1);

        // Le nom dans n8n n'a pas été modifié (pas d'édition inutile).
        let wfs = target.workflows.lock().unwrap();
        let w1 = wfs.get("w1").unwrap();
        assert_eq!(
            w1.get("name").and_then(|v| v.as_str()),
            Some("Ancien Nom"),
            "le nom existant doit être conservé"
        );
    }

    #[test]
    fn test_import_skips_when_name_already_exists() {
        // n8n contient déjà un workflow de ce nom (id différent).
        let target = StatefulMockN8n::new().unwrap();
        target.workflows.lock().unwrap().insert(
            "w99".to_string(),
            serde_json::json!({"id": "w99", "name": "Mon Workflow", "nodes": []}),
        );

        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Mon_Workflow-w1.json"),
            serde_json::to_string(&fixture_workflow("w1", "Mon Workflow")).unwrap(),
        )
        .unwrap();

        let client = N8nApiClient::new(&target.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.import_all().unwrap();

        assert_eq!(report.pushed, 0, "pas de création : nom déjà présent");
        assert_eq!(report.skipped, 1);
        assert_eq!(target.workflow_count(), 1);
    }

    #[test]
    fn test_import_idempotent_second_pass_pushes_nothing() {
        let target = StatefulMockN8n::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("W-777.json"),
            serde_json::to_string(&fixture_workflow("777", "Workflow 777")).unwrap(),
        )
        .unwrap();

        let client = N8nApiClient::new(&target.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());

        // Premier passage : création.
        let r1 = runner.import_all().unwrap();
        assert_eq!(r1.pushed, 1);
        assert_eq!(r1.skipped, 0);

        // Second passage : tout est déjà présent, rien n'est poussé.
        let r2 = runner.import_all().unwrap();
        assert_eq!(r2.pushed, 0, "deuxième import : aucun push");
        assert_eq!(r2.skipped, 1, "deuxième import : skipped par id");
        assert_eq!(target.workflow_count(), 1, "un seul workflow au total");
    }

    #[test]
    fn test_import_post_body_contains_only_whitelisted_keys() {
        let target = StatefulMockN8n::new().unwrap();
        target.clear_posts();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("Whitelist-1.json"),
            serde_json::to_string(&fixture_workflow("1", "Whitelist Test")).unwrap(),
        )
        .unwrap();

        let client = N8nApiClient::new(&target.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.import_all().unwrap();
        assert_eq!(report.pushed, 1);

        let posts = target.received_posts();
        assert_eq!(posts.len(), 1);
        let body = &posts[0].body;

        // Champs serveur absents.
        for forbidden in ["description", "active", "triggerCount", "shared"] {
            assert!(
                body.get(forbidden).is_none(),
                "le champ serveur '{forbidden}' ne doit pas être envoyé"
            );
        }
        // Tous les champs envoyés sont whitelistés.
        if let Some(obj) = body.as_object() {
            for key in obj.keys() {
                assert!(
                    WORKFLOW_KEYS.contains(&key.as_str()),
                    "clé non whitelistée : {key}"
                );
            }
        }
        // settings est présent (défaut).
        assert!(body.get("settings").is_some());
    }

    #[test]
    fn test_export_writes_pipelines_and_root_dirs() {
        let source = StatefulMockN8n::new().unwrap();
        source.workflows.lock().unwrap().insert(
            "w1".to_string(),
            fixture_workflow("w1", "Dual Dir"),
        );

        let dir = tempfile::tempdir().unwrap();
        let mirror = dir.path().join("mirror");
        let client = N8nApiClient::new(&source.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.export_all(Some(&mirror)).unwrap();
        assert_eq!(report.pulled, 1);

        // Canonical dir (n8nPipelines via manager) — ici export_all écrit
        // dans workflows_dir et, si mirror est fourni, dans le miroir.
        assert!(dir.path().join("Dual_Dir-w1.json").exists());
        assert!(mirror.join("Dual_Dir-w1.json").exists());
    }

    #[test]
    fn test_export_prunes_stale_in_both_dirs() {
        let source = StatefulMockN8n::new().unwrap();
        // Aucune workflow distante : tout fichier local est obsolète.
        let dir = tempfile::tempdir().unwrap();
        let mirror = dir.path().join("mirror");
        std::fs::write(dir.path().join("Old-999.json"), "{}").unwrap();
        std::fs::create_dir_all(&mirror).unwrap();
        std::fs::write(mirror.join("Old-888.json"), "{}").unwrap();

        let client = N8nApiClient::new(&source.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.export_all(Some(&mirror)).unwrap();
        assert_eq!(report.pulled, 0);

        assert!(!dir.path().join("Old-999.json").exists(), "orphelin supprimé");
        assert!(
            !mirror.join("Old-888.json").exists(),
            "orphelin miroir supprimé"
        );
    }

    #[test]
    fn test_import_dedup_across_pipelines_and_root_dirs() {
        // Même fichier (même id) présent dans n8nPipelines et à la racine :
        // le second import est skipped car l'id est déjà dans n8n.
        let target = StatefulMockN8n::new().unwrap();
        let pipelines_dir = tempfile::tempdir().unwrap();
        let root_dir = tempfile::tempdir().unwrap();

        let wf = fixture_workflow("dedup-1", "Dedup Workflow");
        let text = serde_json::to_string(&wf).unwrap();
        std::fs::write(pipelines_dir.path().join("Dedup_Workflow-dedup-1.json"), &text).unwrap();
        std::fs::write(root_dir.path().join("Dedup_Workflow-dedup-1.json"), &text).unwrap();

        let client = N8nApiClient::new(&target.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client.clone(), pipelines_dir.path().to_path_buf());
        let r1 = runner.import_all().unwrap();
        assert_eq!(r1.pushed, 1);

        let runner2 = SyncRunner::new(client, root_dir.path().to_path_buf());
        let r2 = runner2.import_all().unwrap();
        assert_eq!(r2.pushed, 0, "deuxième dossier : skipped (id déjà présent)");
        assert_eq!(r2.skipped, 1);
        assert_eq!(target.workflow_count(), 1, "un seul workflow, pas de doublon");
    }

    #[test]
    fn test_import_invalid_json_skips_without_panic() {
        let target = StatefulMockN8n::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("Broken-1.json"), "ceci n'est pas du json {{{").unwrap();

        let client = N8nApiClient::new(&target.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.import_all().unwrap();

        assert_eq!(report.pushed, 0);
        assert_eq!(report.skipped, 1, "JSON invalide est skipped");
        assert_eq!(target.workflow_count(), 0);
    }

    #[test]
    fn test_import_workflow_without_name_is_created() {
        // Pas de nom : l'import ne doit pas paniquer.
        let target = StatefulMockN8n::new().unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("NoName-55.json"),
            serde_json::to_string(&serde_json::json!({
                "id": "55",
                "nodes": [{"type": "n8n-nodes-base.manualTrigger"}],
            })).unwrap(),
        )
        .unwrap();

        let client = N8nApiClient::new(&target.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.import_all().unwrap();

        assert_eq!(report.pushed, 1, "création même sans nom");
        assert_eq!(target.workflow_count(), 1);
    }

    #[test]
    fn test_export_all_handles_multiple_workflows() {
        let source = StatefulMockN8n::new().unwrap();
        for (i, id) in ["a", "b", "c"].iter().enumerate() {
            source.workflows.lock().unwrap().insert(
                id.to_string(),
                fixture_workflow(id, &format!("Wf {i}")),
            );
        }

        let dir = tempfile::tempdir().unwrap();
        let client = N8nApiClient::new(&source.url(), "key", 5).unwrap();
        let runner = SyncRunner::new(client, dir.path().to_path_buf());
        let report = runner.export_all(None).unwrap();
        assert_eq!(report.pulled, 3);
        assert_eq!(dir.path().read_dir().unwrap().count(), 3, "trois fichiers exportés");
    }
}
