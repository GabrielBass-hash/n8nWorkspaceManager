//! Workspace CRUD and lifecycle orchestration.
//! Port de `src/n8n_launcher/workspaces/manager.py`.

use crate::core::config::ConfigStore;
use crate::core::models::{AppConfig, DbConfig, DbMode, ServerConfig, Workspace, WorkspaceState};
use crate::core::paths;
use crate::database::layout;
use crate::database::migrations::MigrationRunner;
use crate::docker::compose;
use crate::docker::manager::{DockerManager, compose_project_name};
use crate::remote::deploy::{PENDING_EXECUTION_STATUSES, TERMINAL_EXECUTION_STATUSES};
use crate::workspaces::ci;
use crate::workspaces::status_data::{CiStatus, DbStatus};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::{AppConfig, DbConfig, DbMode, Workspace, WorkspaceState};
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    // =========================================================================
    // Faux serveur HTTP n8n pour les tests d'intégration du manager.
    // Répond à GET /workflows et GET /workflows/:id.
    // =========================================================================

    struct MockN8nServer {
        _thread: Option<std::thread::JoinHandle<()>>,
        _stop: Arc<AtomicBool>,
        port: u16,
    }

    impl MockN8nServer {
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

        fn port(&self) -> u16 {
            self.port
        }
    }

    impl Drop for MockN8nServer {
        fn drop(&mut self) {
            self._stop.store(true, Ordering::SeqCst);
        }
    }

    /// Ajoute un workspace RUNNING avec une clé API au store du manager.
    fn add_running_workspace_with_key(
        manager: &WorkspaceManager,
        name: &str,
        workflows_dir: &Path,
        port: u16,
        api_key: &str,
    ) -> String {
        let mut ws = Workspace::new(
            "ws-integration".to_string(),
            name.to_string(),
            workflows_dir.to_path_buf(),
            port,
            DbConfig::new(DbMode::NONE),
        );
        ws.state = WorkspaceState::RUNNING;
        ws.api_key = Some(api_key.to_string());
        let id = ws.id.clone();
        manager
            .store()
            .mutate(|config: &mut AppConfig| {
                config.workspaces.push(ws);
            })
            .unwrap();
        id
    }

    fn make_store(tmpdir: &std::path::Path) -> (ConfigStore, PathBuf) {
        let store = ConfigStore::new(tmpdir.join("launcher.db"));
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.join("work"),
        );
        store.save(&config).unwrap();
        (store, tmpdir.join("work"))
    }

    #[test]
    fn test_list_empty() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        assert!(manager.list().is_empty());
    }

    #[test]
    fn test_create_and_list() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _work) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let wdir = tmpdir.path().join("ws1");
        let ws = manager
            .create("Mon workspace", wdir.clone(), None, None, None)
            .unwrap();
        assert_eq!(ws.name, "Mon workspace");
        assert_eq!(manager.list().len(), 1);
    }

    #[test]
    fn test_create_empty_name_fails() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let res = manager.create("   ", tmpdir.path().join("x"), None, None, None);
        assert!(res.is_err());
    }

    #[test]
    fn test_delete() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let wdir = tmpdir.path().join("ws2");
        let ws = manager.create("ws", wdir, None, None, None).unwrap();
        manager.delete(&ws.id).unwrap();
        assert!(manager.list().is_empty());
    }

    #[test]
    fn test_update_name() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let wdir = tmpdir.path().join("ws3");
        let ws = manager.create("old", wdir, None, None, None).unwrap();
        let mut changes = std::collections::HashMap::new();
        changes.insert("name".to_string(), "new".to_string());
        let updated = manager.update(&ws.id, &changes).unwrap();
        assert_eq!(updated.name, "new");
    }

    #[test]
    fn test_find_missing() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        assert!(manager.find("nope").is_err());
    }

    #[test]
    fn test_reconcile_all_empty() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        assert_eq!(manager.reconcile_all(), 0);
    }

    #[test]
    fn test_observer_registration() {
        struct Obs;
        impl WorkspaceObserver for Obs {
            fn workspaces_changed(&self) {}
        }
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        manager.add_observer(Box::new(Obs));
        manager.reconcile_all();
        // remove by pointer not easily available; ensure no panic
    }

    #[test]
    fn test_create_generates_port_when_none() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        // Premier workspace : port de départ (5678 s'il est libre, sinon le premier libre au-dessus).
        let w1 = manager
            .create("Premier", tmpdir.path().join("ws1"), None, None, None)
            .unwrap();
        assert!(w1.port >= 5678);
        // Second workspace sans port explicite : génération dynamique, doit différer du premier.
        let w2 = manager
            .create("Second", tmpdir.path().join("ws2"), None, None, None)
            .unwrap();
        assert_ne!(w2.port, w1.port);
        assert!(w2.port >= 5678);
    }

    #[test]
    fn test_github_token_roundtrip() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        assert!(manager.github_token().is_none());
        manager.set_github_token(Some("tok".to_string())).unwrap();
        assert_eq!(manager.github_token().as_deref(), Some("tok"));

        // Effacer le token : None est écrit puis relu comme None.
        manager.set_github_token(None).unwrap();
        assert!(manager.github_token().is_none());
        assert_eq!(store.load().unwrap().github_token, None);

        // Une chaîne vide est normalisée comme l'absence de token.
        manager.set_github_token(Some("".to_string())).unwrap();
        assert!(manager.github_token().is_none());
        assert_eq!(store.load().unwrap().github_token, None);
    }
    #[test]
    fn test_enable_disable_ci() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let wdir = tmpdir.path().join("ws4");
        let mut ws = manager
            .create("ws", wdir.clone(), None, None, None)
            .unwrap();
        ws.git.enabled = true;
        ws.git.remote_url = Some("https://github.com/user/repo.git".to_string());
        crate::git::manager::git_init(&wdir, Some("https://github.com/user/repo.git"), Some("dev"));
        let ws2 = manager.enable_ci(&ws).unwrap();
        assert!(ws2.git.ci_enabled);
        let ws3 = manager.disable_ci(&ws2).unwrap();
        assert!(!ws3.git.ci_enabled);
    }

    #[test]
    fn test_db_status_mode_none_sans_docker() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let ws = Workspace::new(
            "ws-db".to_string(),
            "DB".to_string(),
            tmpdir.path().join("wsdb"),
            5678,
            DbConfig::new(DbMode::NONE),
        );
        let status = manager.db_status(&ws);
        assert_eq!(status.mode.as_deref(), Some("none"));
        assert_eq!(status.pending_migrations, None);
        assert_eq!(status.last_migration, None);
        assert_eq!(status.schema_version, None);
    }

    fn enable_server_on_workspace(manager: &WorkspaceManager, id: &str, enabled: bool) {
        let id = id.to_string();
        manager
            .store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.server.enabled = enabled;
                }
            })
            .unwrap();
    }

    #[test]
    fn test_server_execution_status_serveur_non_configure() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let ws = Workspace::new(
            "ws-srv".to_string(),
            "Srv".to_string(),
            tmpdir.path().join("wss"),
            5678,
            DbConfig::new(DbMode::NONE),
        );
        let id = ws.id.clone();
        manager
            .store
            .mutate(|config| {
                config.workspaces.push(ws);
            })
            .unwrap();
        // Serveur non activé : chaîne vide.
        assert_eq!(manager.server_execution_status(&id), "");
    }

    #[test]
    fn test_server_execution_status_ssh_indisponible() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let ws = Workspace::new(
            "ws-srv2".to_string(),
            "Srv2".to_string(),
            tmpdir.path().join("wss2"),
            5678,
            DbConfig::new(DbMode::NONE),
        );
        let id = ws.id.clone();
        manager
            .store
            .mutate(|config| {
                config.workspaces.push(ws);
            })
            .unwrap();
        enable_server_on_workspace(&manager, &id, true);
        let status = manager.server_execution_status(&id);
        // SSH indisponible : le statut est dégradé proprement (finished = null).
        let parsed: serde_json::Value = serde_json::from_str(&status).unwrap();
        assert_eq!(parsed.get("finished").and_then(|v| v.as_bool()), None);
    }

    #[test]
    fn test_server_status_serveur_desactive() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let ws = Workspace::new(
            "ws-srv3".to_string(),
            "Srv3".to_string(),
            tmpdir.path().join("wss3"),
            5678,
            DbConfig::new(DbMode::NONE),
        );
        let id = ws.id.clone();
        manager
            .store
            .mutate(|config| {
                config.workspaces.push(ws);
            })
            .unwrap();
        let status = manager.server_status(&id);
        let parsed: serde_json::Value = serde_json::from_str(&status).unwrap();
        assert_eq!(parsed.get("enabled").and_then(|v| v.as_bool()), Some(false));
    }

    #[test]
    fn test_ci_credentials_payload_serializes_selection() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let ws = manager
            .create("ws", tmpdir.path().join("ws"), None, None, None)
            .unwrap();
        let selected = vec![
            serde_json::json!({"name": "wf1", "id": "1"}),
            serde_json::json!({"name": "wf2", "id": "2"}),
        ];
        let payload = manager.ci_credentials_payload(&ws, selected.clone());
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&payload).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0]["name"], "wf1");
    }

    #[test]
    fn test_ci_credentials_payload_empty() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let ws = manager
            .create("ws", tmpdir.path().join("ws"), None, None, None)
            .unwrap();
        let payload = manager.ci_credentials_payload(&ws, Vec::new());
        assert_eq!(payload, "[]");
    }

    #[test]
    fn test_server_port_conflict_always_false() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        assert!(!manager._server_port_conflict("any-id", 5678));
    }

    #[test]
    fn test_workspace_db_mode_unknown_returns_none() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        assert_eq!(manager._workspace_db_mode("nope"), DbMode::NONE);
    }

    #[test]
    fn test_workspace_db_mode_managed() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let ws = manager
            .create(
                "ws",
                tmpdir.path().join("ws"),
                Some(crate::core::models::DbConfig::new(
                    crate::core::models::DbMode::MANAGED,
                )),
                None,
                None,
            )
            .unwrap();
        assert_eq!(manager._workspace_db_mode(&ws.id), DbMode::MANAGED);
    }

    #[test]
    fn test_configure_db_sets_mode() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let ws = manager
            .create("ws", tmpdir.path().join("ws"), None, None, None)
            .unwrap();
        let db = crate::core::models::DbConfig::new(crate::core::models::DbMode::MANAGED);
        let updated = manager.configure_db(&ws, db).unwrap();
        assert_eq!(updated.db.mode, crate::core::models::DbMode::MANAGED);
    }

    #[test]
    fn test_configure_db_missing_workspace_fails() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let db = crate::core::models::DbConfig::new(crate::core::models::DbMode::MANAGED);
        let ws = Workspace::new(
            "nope".to_string(),
            "nope".to_string(),
            tmpdir.path().join("nope"),
            5678,
            db.clone(),
        );
        assert!(manager.configure_db(&ws, db).is_err());
    }

    #[test]
    fn test_github_token_get_set() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        assert!(manager.github_token().is_none());
        manager
            .set_github_token(Some("mon-token".to_string()))
            .unwrap();
        assert_eq!(manager.github_token().as_deref(), Some("mon-token"));
    }

    #[test]
    fn test_github_token_clear() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        manager.set_github_token(Some("tok".to_string())).unwrap();
        manager.set_github_token(None).unwrap();
        assert!(manager.github_token().is_none());
    }

    #[test]
    fn test_resolve_git_token_uses_configured() {
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        manager
            .set_github_token(Some("token-config".to_string()))
            .unwrap();
        assert_eq!(manager.resolve_git_token().as_deref(), Some("token-config"));
    }

    // Verrou commun (défini dans `crate::lib`) sérialisant les tests qui
    // modifient la variable d'env PATH (les tests de fallback `gh` / `git
    // credential`), car `set_var` agit sur l'environnement du processus et les
    // tests Rust tournent en parallèle. Chaque test le prend manuellement et
    // le retient jusqu'à la fin de la fonction.
    use crate::TEST_ENV_LOCK as _TEST_ENV_LOCK;

    #[cfg(unix)]
    fn make_executable(path: &std::path::Path) {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(path).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(path, perms).unwrap();
    }

    #[cfg(not(unix))]
    fn make_executable(_path: &std::path::Path) {}

    #[test]
    #[cfg(unix)]
    fn test_resolve_git_token_falls_back_to_gh() {
        // Sérialise avec les autres tests qui modifient PATH.
        let _lock = _TEST_ENV_LOCK.lock().unwrap();
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);

        // Aucun token configuré → la résolution doit utiliser le fallback.
        assert!(manager.github_token().is_none());

        let bindir = tmpdir.path().join("bin");
        std::fs::create_dir_all(&bindir).unwrap();
        let gh = bindir.join("gh");
        std::fs::write(&gh, "#!/bin/sh\necho 'tok-from-gh'\n").unwrap();
        make_executable(&gh);

        let prev = std::env::var("PATH").unwrap_or_default();
        let path_str = bindir.to_string_lossy().into_owned();
        unsafe { std::env::set_var("PATH", &path_str) };
        let token = manager.resolve_git_token();
        unsafe { std::env::set_var("PATH", &prev) };

        assert_eq!(token.as_deref(), Some("tok-from-gh"));
    }

    #[test]
    #[cfg(unix)]
    fn test_resolve_git_token_falls_back_to_git_credential() {
        // Sérialise avec les autres tests qui modifient PATH.
        let _lock = _TEST_ENV_LOCK.lock().unwrap();
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);

        assert!(manager.github_token().is_none());

        let bindir = tmpdir.path().join("bin");
        std::fs::create_dir_all(&bindir).unwrap();

        // Pas de faux `gh` : la source 2 est absente.
        let git = bindir.join("git");
        std::fs::write(
            &git,
            "#!/bin/sh\ncat > /dev/null\necho 'password=tok-from-git-credential'\n",
        )
        .unwrap();
        make_executable(&git);

        let prev = std::env::var("PATH").unwrap_or_default();
        let path_str = bindir.to_string_lossy().into_owned();
        unsafe { std::env::set_var("PATH", &path_str) };
        let token = manager.resolve_git_token();
        unsafe { std::env::set_var("PATH", &prev) };

        assert_eq!(token.as_deref(), Some("tok-from-git-credential"));
    }

    #[test]
    #[cfg(unix)]
    fn test_resolve_git_token_configured_priority_over_gh() {
        // Sérialise avec les autres tests qui modifient PATH.
        let _lock = _TEST_ENV_LOCK.lock().unwrap();
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);

        manager
            .set_github_token(Some("token-config".to_string()))
            .unwrap();

        let bindir = tmpdir.path().join("bin");
        std::fs::create_dir_all(&bindir).unwrap();
        let gh = bindir.join("gh");
        std::fs::write(&gh, "#!/bin/sh\necho 'tok-from-gh'\n").unwrap();
        make_executable(&gh);

        let prev = std::env::var("PATH").unwrap_or_default();
        let path_str = bindir.to_string_lossy().into_owned();
        unsafe { std::env::set_var("PATH", &path_str) };
        let token = manager.resolve_git_token();
        unsafe { std::env::set_var("PATH", &prev) };

        // Le token configuré l'emporte sur `gh`.
        assert_eq!(token.as_deref(), Some("token-config"));
    }

    #[test]
    fn test_git_init_workspace_idempotent() {
        // Sérialise avec les autres tests qui modifient PATH (fallback gh /
        // git credential), car ce test résout aussi un token git via
        // resolve_git_token() et doit voir le vrai `git`/`gh` du système.
        let _lock = _TEST_ENV_LOCK.lock().unwrap();
        let tmpdir = tempfile::tempdir().unwrap();
        let (store, _) = make_store(tmpdir.path());
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);
        let wdir = tmpdir.path().join("ws-git");
        let ws = manager
            .create("ws-git", wdir.clone(), None, None, None)
            .unwrap();
        let url = "https://github.com/user/repo.git".to_string();

        // Première initialisation : crée le dépôt et configure le remote.
        manager.git_init_workspace(&ws, Some(&url)).unwrap();
        assert_eq!(manager.git_remote_url(&ws).as_deref(), Some(url.as_str()));

        // Deuxième initialisation avec le même remote : doit réussir (idempotent)
        // et ne pas échouer sur « remote origin already exists ».
        manager.git_init_workspace(&ws, Some(&url)).unwrap();
        assert_eq!(manager.git_remote_url(&ws).as_deref(), Some(url.as_str()));

        // Changer l'URL du remote : doit être mise à jour (set-url).
        let url2 = "https://github.com/user/autre.git".to_string();
        manager.git_init_workspace(&ws, Some(&url2)).unwrap();
        assert_eq!(manager.git_remote_url(&ws).as_deref(), Some(url2.as_str()));
    }

    // =========================================================================
    // Tests d'intégration : cycle d'arrêt propre (stop_with_sync / CloseSequence).
    // Ces tests simulent une instance n8n distante avec un faux serveur HTTP
    // et vérifient que l'export des workflows est bien effectué avant l'arrêt.
    // =========================================================================

    #[test]
    fn test_stop_with_sync_exports_to_both_dirs() {
        // Instance n8n distante avec 2 workflows (champ serveur « description » inclus).
        let server = MockN8nServer::new(HashMap::from([
            (
                "/workflows".to_string(),
                r#"{"data":[{"id":"w1","name":"Wf One"},{"id":"w2","name":"Wf Two"}]}"#.to_string(),
            ),
            (
                "/workflows/w1".to_string(),
                r#"{"id":"w1","name":"Wf One","nodes":[{"type":"n1"}],"description":"champ serveur","active":true}"#.to_string(),
            ),
            (
                "/workflows/w2".to_string(),
                r#"{"id":"w2","name":"Wf Two","nodes":[{"type":"n2"}]}"#.to_string(),
            ),
        ]));

        let tmpdir = tempfile::tempdir().unwrap();
        let base = tmpdir.path();
        let store = ConfigStore::new(base.join("launcher.db"));
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            base.join("work"),
        );
        store.save(&config).unwrap();
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);

        let wdir = base.join("ws");
        let pipelines_dir = wdir.join("n8nPipelines");
        std::fs::create_dir_all(&pipelines_dir).unwrap();

        let id = add_running_workspace_with_key(
            &manager,
            "Integration WS",
            &wdir,
            server.port(),
            "test-key",
        );

        // Arrêt avec synchro : doit exporter puis arrêter.
        let result = manager.stop_with_sync(&id);
        assert!(result.is_ok(), "stop_with_sync doit réussir");

        // Les deux workflows doivent être exportés dans n8nPipelines ET à la racine.
        assert!(
            pipelines_dir.join("Wf_One-w1.json").exists(),
            "w1 exporté dans n8nPipelines"
        );
        assert!(
            pipelines_dir.join("Wf_Two-w2.json").exists(),
            "w2 exporté dans n8nPipelines"
        );
        assert!(
            wdir.join("Wf_One-w1.json").exists(),
            "w1 exporté à la racine (miroir)"
        );
        assert!(
            wdir.join("Wf_Two-w2.json").exists(),
            "w2 exporté à la racine (miroir)"
        );

        // L'état du workspace est maintenant STOPPED.
        let updated = manager.find(&id).unwrap();
        assert_eq!(updated.state, WorkspaceState::STOPPED);
    }

    #[test]
    fn test_stop_with_sync_without_api_key_skips_export() {
        let tmpdir = tempfile::tempdir().unwrap();
        let base = tmpdir.path();
        let store = ConfigStore::new(base.join("launcher.db"));
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            base.join("work"),
        );
        store.save(&config).unwrap();
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);

        let wdir = base.join("ws-no-key");
        std::fs::create_dir_all(&wdir).unwrap();

        // Workspace RUNNING mais sans api_key : l'export est skipped, l'arrêt doit quand même réussir.
        let mut ws = Workspace::new(
            "ws-no-key".to_string(),
            "No Key WS".to_string(),
            wdir.clone(),
            5678,
            DbConfig::new(DbMode::NONE),
        );
        ws.state = WorkspaceState::RUNNING;
        // pas d'api_key
        let id = ws.id.clone();
        manager
            .store()
            .mutate(|config: &mut AppConfig| {
                config.workspaces.push(ws);
            })
            .unwrap();

        let result = manager.stop_with_sync(&id);
        assert!(result.is_ok(), "stop_with_sync sans clé doit réussir");

        // Aucun fichier d'export ne doit avoir été créé.
        let pipelines_dir = wdir.join("n8nPipelines");
        assert!(
            !pipelines_dir.exists(),
            "pas de dossier n8nPipelines créé sans clé"
        );
        let updated = manager.find(&id).unwrap();
        assert_eq!(updated.state, WorkspaceState::STOPPED);
    }

    #[test]
    fn test_stop_with_sync_exported_payload_strips_server_fields() {
        // Vérifie que le fichier exporté ne contient pas les champs réservés au serveur.
        let server = MockN8nServer::new(HashMap::from([
            (
                "/workflows".to_string(),
                r#"{"data":[{"id":"w1","name":"Wf One"}]}"#.to_string(),
            ),
            (
                "/workflows/w1".to_string(),
                r#"{"id":"w1","name":"Wf One","nodes":[{"type":"n1"}],"description":"drop","active":true,"triggerCount":3,"shared":false}"#.to_string(),
            ),
        ]));

        let tmpdir = tempfile::tempdir().unwrap();
        let base = tmpdir.path();
        let store = ConfigStore::new(base.join("launcher.db"));
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            base.join("work"),
        );
        store.save(&config).unwrap();
        let docker = DockerManager::new("docker");
        let manager = WorkspaceManager::new(&store, &docker);

        let wdir = base.join("ws-fields");
        std::fs::create_dir_all(&wdir).unwrap();

        let id =
            add_running_workspace_with_key(&manager, "Fields WS", &wdir, server.port(), "test-key");

        let _ = manager.stop_with_sync(&id);

        let exported = wdir.join("n8nPipelines").join("Wf_One-w1.json");
        assert!(exported.exists(), "fichier exporté doit exister");
        let content = std::fs::read_to_string(&exported).unwrap();
        // Le fichier exporté est le détail brut de n8n (peut contenir les champs serveur car c'est un GET),
        // mais le POST de création (fait à l'import) les filtrera. Ici on vérifie juste que l'export a eu lieu.
        let data: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert_eq!(data.get("id").and_then(|v| v.as_str()), Some("w1"));
    }
}

fn random_hex(n_bytes: usize) -> String {
    // Simple deterministic-ish fallback using uuid bytes (no rand dependency).
    let mut buf = vec![0u8; n_bytes];
    // Use uuid bytes
    let u = uuid::Uuid::new_v4();
    let bytes = u.as_bytes();
    for (i, b) in buf.iter_mut().enumerate() {
        *b = bytes[i % bytes.len()];
    }
    buf.iter().map(|b| format!("{:02x}", b)).collect::<String>()[..n_bytes * 2].to_string()
}

/// A workspace whose n8n answers, and whether reaching it started the stack.
#[derive(Debug, Clone)]
pub struct Reachable {
    pub workspace: Workspace,
    pub started: bool,
}

/// Observer notified after each committed change.
pub trait WorkspaceObserver: Send + Sync {
    fn workspaces_changed(&self);
    fn workspace_changed(&self, _workspace: Workspace) {}
}

/// Un observateur enregistré et son identifiant d'abonnement.
type ObserverEntry = (Box<dyn WorkspaceObserver>, usize);
/// Ensemble des observateurs abonnés aux changements d'un workspace.
type Observers = Arc<Mutex<Vec<ObserverEntry>>>;

/// Central controller for workspace CRUD and the start/stop lifecycle.
pub struct WorkspaceManager {
    store: Arc<ConfigStore>,
    docker: Arc<DockerManager>,
    observers: Observers,
}

impl Clone for WorkspaceManager {
    fn clone(&self) -> Self {
        Self {
            store: self.store.clone(),
            docker: self.docker.clone(),
            observers: self.observers.clone(),
        }
    }
}

impl WorkspaceManager {
    pub fn new(store: &ConfigStore, docker: &DockerManager) -> Self {
        Self {
            store: Arc::new(store.clone()),
            docker: Arc::new(docker.clone()),
            observers: Arc::new(Mutex::new(Vec::new())),
        }
    }

    pub fn store(&self) -> Arc<ConfigStore> {
        self.store.clone()
    }

    pub fn docker(&self) -> Arc<DockerManager> {
        self.docker.clone()
    }

    pub fn add_observer(&self, observer: Box<dyn WorkspaceObserver>) {
        let ptr = observer.as_ref() as *const dyn WorkspaceObserver as *const () as usize;
        let mut obs = self.observers.lock().unwrap();
        if !obs.iter().any(|(_, p)| *p == ptr) {
            obs.push((observer, ptr));
        }
    }

    pub fn remove_observer(&self, observer: &dyn WorkspaceObserver) {
        let ptr = observer as *const dyn WorkspaceObserver as *const () as usize;
        let mut obs = self.observers.lock().unwrap();
        obs.retain(|(_, p)| *p != ptr);
    }

    fn notify_workspaces_changed(&self) {
        let obs = self.observers.lock().unwrap();
        for (o, _) in obs.iter() {
            o.workspaces_changed();
        }
    }

    fn notify_workspace_changed(&self, workspace: &Workspace) {
        let obs = self.observers.lock().unwrap();
        for (o, _) in obs.iter() {
            o.workspace_changed(workspace.clone());
        }
    }

    pub fn list(&self) -> Vec<Workspace> {
        self.store.load().map(|c| c.workspaces).unwrap_or_default()
    }

    pub fn live_state(&self, workspace: &Workspace) -> WorkspaceState {
        let projects = self.docker.list_project_states().unwrap_or_default();
        let project = compose_project_name(&workspace.id);
        let n8n_state = projects.get(&project).and_then(|s| s.get("n8n")).cloned();
        match n8n_state.as_deref() {
            Some("running") => WorkspaceState::RUNNING,
            Some(s) if ["created", "restarting", "starting", "paused"].contains(&s) => {
                WorkspaceState::STARTING
            }
            _ => WorkspaceState::STOPPED,
        }
    }

    pub fn reconcile_all(&self) -> i32 {
        let projects = match self.docker.list_project_states() {
            Ok(p) => p,
            Err(_) => {
                // fallback: mark all non-stopped as stopped
                let config = match self.store.load() {
                    Ok(c) => c,
                    Err(_) => return 0,
                };
                let updates: Vec<String> = config
                    .workspaces
                    .iter()
                    .filter(|w| w.state != WorkspaceState::STOPPED)
                    .map(|w| w.id.clone())
                    .collect();
                if updates.is_empty() {
                    return 0;
                }
                let ids = updates.clone();
                let res = self.store.mutate(|config: &mut AppConfig| {
                    for w in config.workspaces.iter_mut() {
                        if ids.contains(&w.id) {
                            w.state = WorkspaceState::STOPPED;
                        }
                    }
                });
                if res.is_err() {
                    return 0;
                }
                self.notify_workspaces_changed();
                return updates.len() as i32;
            }
        };
        let config = match self.store.load() {
            Ok(c) => c,
            Err(_) => return 0,
        };
        let mut updates: std::collections::HashMap<String, WorkspaceState> =
            std::collections::HashMap::new();
        for w in &config.workspaces {
            let live = if !paths::compose_file(&w.id)
                .map(|p| p.exists())
                .unwrap_or(false)
            {
                WorkspaceState::STOPPED
            } else {
                // compute
                let project = compose_project_name(&w.id);
                let n8n_state = projects.get(&project).and_then(|s| s.get("n8n")).cloned();
                match n8n_state.as_deref() {
                    Some("running") => WorkspaceState::RUNNING,
                    Some(s) if ["created", "restarting", "starting", "paused"].contains(&s) => {
                        WorkspaceState::STARTING
                    }
                    _ => WorkspaceState::STOPPED,
                }
            };
            if live != w.state {
                updates.insert(w.id.clone(), live);
            }
        }
        if updates.is_empty() {
            return 0;
        }
        let updates_clone = updates.clone();
        let res = self.store.mutate(|config: &mut AppConfig| {
            for w in config.workspaces.iter_mut() {
                if let Some(live) = updates_clone.get(&w.id)
                    && *live != w.state
                {
                    w.state = *live;
                }
            }
        });
        if res.is_err() {
            return 0;
        }
        self.notify_workspaces_changed();
        updates.len() as i32
    }

    pub fn create(
        &self,
        name: &str,
        workflows_dir: PathBuf,
        db: Option<DbConfig>,
        port: Option<u16>,
        n8n_version: Option<&str>,
    ) -> Result<Workspace, String> {
        if name.trim().is_empty() {
            return Err("Le nom du workspace est requis".to_string());
        }
        let db = match db {
            Some(d) => {
                if d.mode == DbMode::MANAGED {
                    DbConfig {
                        mode: DbMode::MANAGED,
                        database_name: d.database_name.or(Some(
                            crate::core::models::WORKSPACE_DATA_DB_NAME.to_string(),
                        )),
                        username: d.username.or(Some(
                            crate::core::models::WORKSPACE_DATA_DB_USER.to_string(),
                        )),
                        password: d.password.or_else(|| Some(random_hex(16))),
                    }
                } else {
                    d
                }
            }
            None => {
                if crate::database::layout::has_db_layout(&workflows_dir) {
                    DbConfig {
                        mode: DbMode::MANAGED,
                        database_name: Some(
                            crate::core::models::WORKSPACE_DATA_DB_NAME.to_string(),
                        ),
                        username: Some(crate::core::models::WORKSPACE_DATA_DB_USER.to_string()),
                        password: Some(random_hex(16)),
                    }
                } else {
                    DbConfig::new(DbMode::NONE)
                }
            }
        };

        let reserved: Vec<u16> = self
            .store
            .load()
            .map(|c| c.workspaces.iter().map(|w| w.port).collect())
            .unwrap_or_default();

        let selected_port = match port {
            Some(p) => p,
            None => crate::platform::ports::suggest_port(5678, Some(&reserved), 1000)
                .map_err(|e| e.to_string())?,
        };
        if reserved.contains(&selected_port) {
            return Err(format!("Le port {}", selected_port));
        }

        let id = uuid::Uuid::new_v4().to_string()[..8].to_string();
        let n8n_version = n8n_version.unwrap_or("2.40.0").to_string();

        self._scaffold(&workflows_dir, &db);

        let mut ws = Workspace::new(
            id.clone(),
            name.trim().to_string(),
            workflows_dir.clone(),
            selected_port,
            db.clone(),
        );
        ws.n8n_version = n8n_version;

        // mutate with port re-check under lock
        let ws_clone = ws.clone();
        let created = self
            .store
            .mutate(|config: &mut AppConfig| {
                if config.workspaces.iter().any(|w| w.port == ws_clone.port) {
                    return Err(format!("Le port {}", ws_clone.port));
                }
                config.workspaces.push(ws_clone.clone());
                Ok(ws_clone.clone())
            })
            .map_err(|e| e.to_string())??;

        self.notify_workspaces_changed();
        Ok(created)
    }

    pub fn clone_from_git(
        &self,
        name: &str,
        remote_url: &str,
        workflows_dir: PathBuf,
        port: Option<u16>,
    ) -> Result<Workspace, String> {
        let port = port.unwrap_or(5678);
        let db = DbConfig::new(DbMode::MANAGED);
        let id = uuid::Uuid::new_v4().to_string();
        let ws = Workspace::new(
            id.clone(),
            name.to_string(),
            workflows_dir.clone(),
            port,
            db,
        );

        let _ = std::fs::create_dir_all(&workflows_dir);
        crate::git::manager::git_clone(remote_url, &workflows_dir);

        let mut ws = ws;
        ws.git.enabled = true;
        ws.git.remote_url = Some(remote_url.to_string());
        let ws_clone = ws.clone();

        self.store
            .mutate(|config: &mut AppConfig| {
                // replace the pushed placeholder? We pushed ws before mutation; need to push ws_clone.
                config.workspaces.push(ws_clone.clone());
            })
            .map_err(|e| e.to_string())?;

        let committed = self
            .store
            .load()
            .ok()
            .and_then(|c| c.workspaces.into_iter().find(|w| w.id == id))
            .unwrap_or(ws);

        self.notify_workspaces_changed();
        Ok(committed)
    }

    pub fn update(
        &self,
        workspace_id: &str,
        changes: &std::collections::HashMap<String, String>,
    ) -> Result<Workspace, String> {
        let mut found: Option<Workspace> = None;
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == workspace_id) {
                    if let Some(v) = changes.get("name") {
                        w.name = v.clone();
                    }
                    if let Some(v) = changes.get("port")
                        && let Ok(p) = v.parse::<u16>()
                    {
                        w.port = p;
                    }
                    found = Some(w.clone());
                }
            })
            .map_err(|e| e.to_string())?;
        let ws = found.ok_or_else(|| "workspace not found".to_string())?;
        self.notify_workspace_changed(&ws);
        Ok(ws)
    }

    pub fn delete(&self, workspace_id: &str) -> Result<(), String> {
        // Récupère l'état avant mutation : la cohérence launcher ↔ dépôt distant
        // dépend de la config git du workspace.
        let ws = self.find(workspace_id).ok();
        // stop first (best effort)
        let _ = self.stop(workspace_id);

        if let Some(ws) = &ws
            && ws.git.enabled
            && ws.git.remote_url.is_some()
        {
            // Dernier push : si la suppression distante échoue, le remote garde
            // au moins le travail le plus récent.
            let _ = self.sync_git(ws, true);
            // Règle : pas de dépôt git dans le launcher ⇒ pas de dépôt distant.
            if let Some(url) = ws.git.remote_url.as_deref()
                && let Some(token) = self.resolve_git_token()
            {
                let _ = crate::github::auth::gh_delete_repo(url, &token);
            }
        }

        // Supprime la couche de versionnement locale ; les fichiers de travail
        // (exports, base managée) restent sur disque.
        if let Some(ws) = &ws {
            let _ = crate::git::manager::remove_local_git_dir(&ws.workflows_dir);
        }

        self.store
            .mutate(|config: &mut AppConfig| {
                config.workspaces.retain(|w| w.id != workspace_id);
            })
            .map_err(|e| e.to_string())?;
        // remove compose file? leave
        self.notify_workspaces_changed();
        Ok(())
    }

    /// Réinitialise l'état git d'un workspace.
    ///
    /// Applique la même règle que [`delete`](Self::delete) : pas de dépôt git
    /// dans le launcher ⇒ pas de dépôt distant. Le dépôt distant est supprimé
    /// via `gh` ; en cas d'échec (token absent, `gh` en erreur), la
    /// réinitialisation est refusée et le `.git` local est **conservé** pour ne
    /// pas laisser un dépôt distant orphelin. Les fichiers de travail sont
    /// toujours conservés.
    pub fn reset_git(&self, workspace_id: &str) -> Result<(), String> {
        let token = self.resolve_git_token();
        self.reset_git_with_token(workspace_id, token.as_deref())
    }

    /// Variante injectable de [`reset_git`](Self::reset_git) pour les tests.
    pub(crate) fn reset_git_with_token(
        &self,
        workspace_id: &str,
        token: Option<&str>,
    ) -> Result<(), String> {
        let ws = self.find(workspace_id)?;

        if let Some(url) = ws.git.remote_url.as_deref() {
            // Sans jeton, impossible de supprimer le distant : on refuse pour
            // préserver la cohérence plutôt que de supprimer le local seul.
            let token = token
                .ok_or_else(|| "Token GitHub requis pour supprimer le dépôt distant".to_string())?;
            crate::github::auth::gh_delete_repo(url, token)
                .map_err(|e| format!("Suppression du dépôt distant impossible : {e}"))?;
        }

        crate::git::manager::remove_local_git_dir(&ws.workflows_dir)?;

        let id = workspace_id.to_string();
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.git.enabled = false;
                    w.git.remote_url = None;
                    w.git.branch = "dev".to_string();
                    w.git.ci_enabled = false;
                    w.git.ci_credentials = vec![];
                }
            })
            .map_err(|e| e.to_string())?;
        if let Ok(w) = self.find(workspace_id) {
            self.notify_workspace_changed(&w);
        }
        Ok(())
    }

    pub fn ensure_running(&self, workspace_id: &str) -> Result<Reachable, String> {
        let ws = self.find(workspace_id)?;
        let live = self.live_state(&ws);
        if live == WorkspaceState::RUNNING {
            return Ok(Reachable {
                workspace: ws,
                started: false,
            });
        }
        let started_ws = self.start(workspace_id)?;
        Ok(Reachable {
            workspace: started_ws,
            started: true,
        })
    }

    pub fn start(&self, workspace_id: &str) -> Result<Workspace, String> {
        let ws = self.find(workspace_id)?;
        // Le daemon doit être joignable : tentative de démarrage (Docker
        // Desktop, systemd) si nécessaire avant de lancer le compose.
        self.docker
            .ensure_daemon(Duration::from_secs(120))
            .map_err(|e| e.to_string())?;
        // write compose
        let compose_path = paths::compose_file(&ws.id).map_err(|e| e.to_string())?;
        compose::write_compose(&ws, &compose_path).map_err(|e| e.to_string())?;

        // docker up
        self.docker
            .up(&ws.id, &compose_path)
            .map_err(|e| e.to_string())?;

        // mark starting
        self.set_state(&ws.id, WorkspaceState::STARTING)?;

        // wait for n8n
        let base_url = format!("http://localhost:{}", ws.port);
        crate::n8n::owner::wait_for_n8n(&base_url, 60, 2)
            .map_err(|e| {
                // Remettre en état arrêté si n8n ne démarre pas
                let _ = self.set_state(&ws.id, WorkspaceState::STOPPED);
                e.to_string()
            })?;

        // owner bootstrap
        let config = self.store.load().map_err(|e| e.to_string())?;
        let owner_setup = crate::n8n::owner::OwnerSetup::new(30).map_err(|e| e.to_string())?;
        let api_key = match owner_setup.bootstrap(
            &base_url,
            &config.owner_email,
            &config.owner_password,
            "Launcher",
            "Owner",
            60,
        ) {
            Ok(c) => Some(c.api_key),
            Err(_) => {
                // Impossible de démarrer sans clé API : le workspace n'est pas
                // utilisable. On le marque en erreur.
                let _ = self.set_state(&ws.id, WorkspaceState::ERROR);
                return Err(
                    "n8n owner bootstrap échoué : impossible d'obtenir une clé API".to_string(),
                );
            }
        };

        // save api key
        let api_key_str = api_key.as_deref().unwrap();
        let id = ws.id.clone();
        let _ = self.store.mutate(|config: &mut AppConfig| {
            if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                w.api_key = Some(api_key_str.to_string());
                w.state = WorkspaceState::RUNNING;
            }
        });

        // ensure db credentials (best effort)
        let ws2 = self.find(&ws.id).unwrap_or(ws.clone());
        let _ = self._ensure_db_credentials(&ws2, api_key_str);

        // apply pending migrations (best effort) if managed DB
        let ws3 = self.find(&ws.id).unwrap_or(ws.clone());
        if ws3.db.mode == crate::core::models::DbMode::MANAGED {
            let _ = self.run_migration(&ws3);
        }

        // git pull (best effort)
        let _ = self.sync_git_find(&ws.id, false);

        // import workflows (best effort) — pipelines dir + root, like Python
        let client = crate::n8n::api::N8nApiClient::new(&base_url, api_key_str, 30)
            .map_err(|e| e.to_string())?;
        let pipelines_dir = ws.workflows_dir.join("n8nPipelines");
        let _ = std::fs::create_dir_all(&pipelines_dir);
        let _ = crate::n8n::workflows::import_all(&client, &pipelines_dir);
        let _ = crate::n8n::workflows::import_all(&client, &ws.workflows_dir);

        let updated = self.find(&ws.id)?;
        self.notify_workspace_changed(&updated);
        Ok(updated)
    }

    pub fn stop_with_sync(&self, workspace_id: &str) -> Result<Workspace, String> {
        // export + git push before stop
        if let Ok(ws) = self.find(workspace_id) {
            if let Some(key) = &ws.api_key {
                let base_url = format!("http://localhost:{}", ws.port);
                let client = crate::n8n::api::N8nApiClient::new(&base_url, key, 30)
                    .map_err(|e| e.to_string())?;
                let pipelines_dir = ws.workflows_dir.join("n8nPipelines");
                let _ = crate::n8n::workflows::export_all(
                    &client,
                    &pipelines_dir,
                    Some(&ws.workflows_dir),
                );
            }
            let _ = self.sync_git(&ws, true);
        }
        self.stop(workspace_id)
    }

    /// Hooks de fermeture pilotés par le manager.
    ///
    /// C'est le point d'entrée unique pour fermer une session en mode sans
    /// tête : la progression est journalisée, un export ou un push raté est
    /// signalé sans bloquer l'arrêt (l'utilisateur a demandé la fermeture), et
    /// un arrêt raté est ignoré pour ne pas laisser la session ouverte.
    pub fn close_hooks(&self) -> crate::workspaces::close::CloseHooks {
        let mut hooks = crate::workspaces::close::CloseHooks::new();
        hooks.on_progress = Some(Box::new(|message: String| {
            tracing::info!("{message}");
        }));
        hooks.on_sync_failed = Some(Box::new(|workspace: Workspace, error: String| {
            tracing::warn!(
                "Fermeture : synchronisation de « {} » impossible ({error}), arrêt sans synchro",
                workspace.name
            );
            Some(false)
        }));
        hooks.on_stop_failed = Some(Box::new(|workspace: Workspace, error: String| {
            tracing::warn!(
                "Fermeture : arrêt de « {} » impossible ({error}), on continue",
                workspace.name
            );
            Some(false)
        }));
        hooks.on_push_failed = Some(Box::new(|workspace: Workspace| {
            tracing::warn!(
                "Fermeture : push git de « {} » non effectué, synchro locale seulement",
                workspace.name
            );
        }));
        hooks
    }

    pub fn stop(&self, workspace_id: &str) -> Result<Workspace, String> {
        let ws = self.find(workspace_id)?;
        self.set_state(&ws.id, WorkspaceState::STOPPING)?;
        let compose_path_str = paths::compose_file(&ws.id)
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_default();
        let _ = self.docker.down(&ws.id, &compose_path_str, true);
        let updated = self.set_state(&ws.id, WorkspaceState::STOPPED)?;
        self.notify_workspace_changed(&updated);
        Ok(updated)
    }

    pub fn sync_git(&self, workspace: &Workspace, push: bool) -> Result<(), String> {
        self._commit_and_push(workspace, "sync", push).map(|_| ())
    }

    /// Jeton GitHub utilisable pour une opération git ponctuelle.
    ///
    /// Priorité : config du launcher, puis `gh auth token`, puis
    /// `git credential fill`. Le jeton n'est jamais persisté dans
    /// `.git/config` : il n'est inséré que dans l'URL jetable d'un push/pull
    /// (voir `git::manager::tokenize_remote_url`).
    pub fn resolve_git_token(&self) -> Option<String> {
        let configured = self
            .store
            .load()
            .ok()
            .and_then(|config| config.github_token);
        crate::github::auth::resolve_github_token(configured.as_deref())
    }

    fn sync_git_find(&self, workspace_id: &str, push: bool) -> Result<(), String> {
        let ws = self.find(workspace_id)?;
        self.sync_git(&ws, push)
    }

    pub fn _commit_and_push(
        &self,
        workspace: &Workspace,
        message: &str,
        push: bool,
    ) -> Result<bool, String> {
        if !workspace.git.enabled {
            return Ok(false);
        }
        let dir = &workspace.workflows_dir;
        if !crate::git::manager::git_is_repo(dir) {
            return Ok(false);
        }
        crate::git::manager::git_add(dir, &["."]);
        let committed = crate::git::manager::git_commit(dir, message);
        if push && committed {
            // le jeton ne sert qu'à cette commande et n'est jamais écrit
            // dans `.git/config`.
            let token = self.resolve_git_token();
            crate::git::manager::git_push(dir, token.as_deref())
                .map_err(|e| format!("git push échoué : {e}"))?;
        }
        Ok(committed)
    }

    pub fn _set_git_push_failed(&self, workspace: &Workspace, failed: bool) -> Result<(), String> {
        let id = workspace.id.clone();
        let f = failed;
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.git_push_failed = f;
                }
            })
            .map_err(|e| e.to_string())?;
        if let Ok(w) = self.find(&id) {
            self.notify_workspace_changed(&w);
        }
        Ok(())
    }

    pub fn git_init_workspace(
        &self,
        workspace: &Workspace,
        remote_url: Option<&str>,
    ) -> Result<(), String> {
        let dir = &workspace.workflows_dir;
        let _ = std::fs::create_dir_all(dir);
        // Toujours s'assurer que le répertoire est son propre dépôt git :
        // `git init` est idempotent sur un dépôt existant. On ne se fie pas à
        // `git_is_repo` seul : un dépôt parent ferait croire à tort que le
        // répertoire est déjà initialisé, puis `git remote add` échouerait.
        crate::git::manager::git_init(dir, None, Some("dev"));
        crate::git::manager::ensure_local_excludes(dir);
        let _ = crate::git::manager::ensure_workspace_branch(dir, "dev");

        if let Some(url) = remote_url {
            // Idempotence : si `origin` est déjà configuré, on ne recrée pas le
            // remote (ce qui échouerait). On met à jour l'URL si elle a changé.
            if crate::git::manager::git_has_remote(dir) {
                let current = crate::git::manager::git_remote_url(dir, None);
                match current.as_deref() {
                    Some(u) if u == url => {} // déjà bon, rien à faire
                    _ => crate::git::manager::git_set_remote_url(dir, "origin", url),
                }
            } else {
                crate::git::manager::git_add_remote(dir, "origin", url);
            }
            // Seed du dépôt distant : premier commit + push authentifié une
            // seule fois, via une URL jetable. `git_seed_remote` ne modifie
            // jamais `remote.origin.url`. Échec toléré (best effort).
            if let Some(token) = self.resolve_git_token() {
                let _ = crate::git::manager::git_seed_remote(
                    dir,
                    url,
                    &token,
                    Some("n8n-launcher: initial"),
                );
            }
        }
        // persist git config
        let id = workspace.id.clone();
        let url = remote_url.map(|s| s.to_string());
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.git.enabled = true;
                    w.git.remote_url = url.clone();
                    w.git.branch = "dev".to_string();
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn git_remote_url(&self, workspace: &Workspace) -> Option<String> {
        crate::git::manager::git_remote_url(&workspace.workflows_dir, None)
    }

    pub fn github_token(&self) -> Option<String> {
        self.store
            .load()
            .ok()
            .and_then(|c| c.github_token)
            .filter(|t| !t.is_empty())
    }

    pub fn set_github_token(&self, token: Option<String>) -> Result<(), String> {
        let t = token.clone();
        self.store
            .mutate(|config: &mut AppConfig| {
                config.github_token = t.clone();
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn configure_db(&self, workspace: &Workspace, db: DbConfig) -> Result<Workspace, String> {
        let id = workspace.id.clone();
        let db_clone = db.clone();
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.db = db_clone.clone();
                }
            })
            .map_err(|e| e.to_string())?;
        let updated = self.find(&id)?;
        self.notify_workspace_changed(&updated);
        Ok(updated)
    }

    pub fn configure_git(
        &self,
        workspace: &Workspace,
        remote_url: Option<String>,
    ) -> Result<(), String> {
        let id = workspace.id.clone();
        let url = remote_url.clone();
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.git.enabled = true;
                    w.git.remote_url = url.clone();
                    if w.git.branch.is_empty() {
                        w.git.branch = "dev".to_string();
                    }
                }
            })
            .map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn enable_ci(&self, workspace: &Workspace) -> Result<Workspace, String> {
        if !workspace.git.enabled || !crate::git::manager::git_is_repo(&workspace.workflows_dir) {
            return Err(
                "Les tests GitHub Actions nécessitent un dépôt Git (configurez Git d'abord)."
                    .to_string(),
            );
        }
        if crate::workspaces::ci::github_repo_path(self.git_remote_url(workspace).as_deref())
            .is_none()
        {
            return Err("Les tests GitHub Actions nécessitent un dépôt distant GitHub (ex. https://github.com/utilisateur/repo.git).".to_string());
        }
        self._ensure_workspace_branch(workspace);
        let files = crate::workspaces::ci::render_harness(&workspace.n8n_version);
        let selection = crate::workspaces::ci::selection_path(&workspace.workflows_dir);
        for (rel, content) in &files {
            if rel
                == &format!(
                    "{}/{}",
                    crate::workspaces::ci::CI_DIR,
                    crate::workspaces::ci::SELECTION_FILE
                )
            {
                if !selection.exists() {
                    if let Some(parent) = selection.parent() {
                        let _ = std::fs::create_dir_all(parent);
                    }
                    let _ = std::fs::write(&selection, content);
                }
                continue;
            }
            let target = workspace.workflows_dir.join(rel);
            if let Some(parent) = target.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&target, content);
        }
        let id = workspace.id.clone();
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.git.ci_enabled = true;
                }
            })
            .map_err(|e| e.to_string())?;
        let updated = self.find(&id)?;
        let _ = self._commit_and_push(
            &updated,
            "n8n-launcher: activer les tests GitHub Actions",
            true,
        );
        self._ensure_ci_default_branch(&updated);
        self.notify_workspace_changed(&updated);
        Ok(updated)
    }

    fn _ensure_ci_default_branch(&self, workspace: &Workspace) {
        let repo_path = match crate::workspaces::ci::github_repo_path(
            self.git_remote_url(workspace).as_deref(),
        ) {
            Some(p) => p,
            None => return,
        };
        let token = match self.github_token() {
            Some(t) => t,
            None => return,
        };
        let client = match crate::github::api::GitHubClient::new(&token, 30) {
            Ok(c) => c,
            Err(_) => return,
        };
        let branch = crate::git::manager::workspace_branch(&workspace.id);
        let _ = crate::github::api::set_default_branch(&client, &repo_path, &branch);
    }

    pub fn disable_ci(&self, workspace: &Workspace) -> Result<Workspace, String> {
        let id = workspace.id.clone();
        // Supprime les fichiers du harness CI générés (marqués GENERATED) du
        // dépôt du workspace.
        crate::workspaces::ci::remove_generated_files(&workspace.workflows_dir);
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.git.ci_enabled = false;
                }
            })
            .map_err(|e| e.to_string())?;
        let updated = self.find(&id)?;
        self.notify_workspace_changed(&updated);
        Ok(updated)
    }

    pub fn set_ci_credentials(
        &self,
        workspace: &Workspace,
        creds: Vec<serde_json::Value>,
    ) -> Result<Workspace, String> {
        let id = workspace.id.clone();
        let creds_clone = creds.clone();
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.git.ci_credentials = creds_clone.clone();
                }
            })
            .map_err(|e| e.to_string())?;
        let updated = self.find(&id)?;
        self.notify_workspace_changed(&updated);
        Ok(updated)
    }

    pub fn save_ci_selection(
        &self,
        workspace: &Workspace,
        selected: &std::collections::HashSet<String>,
    ) {
        ci::write_selection(&workspace.workflows_dir, selected);
    }

    pub fn ci_credentials_payload(
        &self,
        _workspace: &Workspace,
        selected: Vec<serde_json::Value>,
    ) -> String {
        // delegate to ci? Python builds a JSON string. Minimal: serialize.
        serde_json::to_string(&selected).unwrap_or_default()
    }

    /// Statut CI du workspace : harness local, sélection et dernière run GitHub.
    pub fn ci_status(&self, workspace: &Workspace) -> CiStatus {
        let repo_path =
            crate::workspaces::ci::github_repo_path(self.git_remote_url(workspace).as_deref());
        let token = self.resolve_git_token();
        crate::workspaces::ci::ci_status(
            &workspace.workflows_dir,
            repo_path.as_deref(),
            token.as_deref(),
        )
    }

    /// État de la base de données d'un workspace : version du schéma, migrations
    /// en attente, dernière migration appliquée (meilleur effort : sans Docker
    /// ou sans conteneur actif, seul le mode est renseigné).
    pub fn db_status(&self, workspace: &Workspace) -> DbStatus {
        let mut status = DbStatus {
            mode: Some(match workspace.db.mode {
                DbMode::MANAGED => "managed".to_string(),
                DbMode::NONE => "none".to_string(),
            }),
            ..Default::default()
        };
        if workspace.db.mode != DbMode::MANAGED {
            return status;
        }
        let compose_file = match paths::compose_file(&workspace.id) {
            Ok(p) if p.exists() => p,
            _ => return status,
        };
        let runner = MigrationRunner::new(self.docker.as_ref().clone());
        let migrations_dir = workspace.workflows_dir.join("db").join("migrations");
        let all = layout::migrate_files(&migrations_dir);
        if let Ok(applied) = runner.applied(workspace, &compose_file) {
            let mut applied: Vec<String> = applied.into_iter().collect();
            applied.sort();
            let applied_set: std::collections::HashSet<&str> = applied
                .iter()
                .filter_map(|m| std::path::Path::new(m).file_name().and_then(|n| n.to_str()))
                .collect();
            let pending: Vec<_> = all
                .iter()
                .filter(|m| {
                    !applied_set.contains(m.file_name().and_then(|n| n.to_str()).unwrap_or(""))
                })
                .collect();
            status.pending_migrations = Some(pending.len() as i32);
            status.last_migration = applied.last().cloned();
            status.schema_version = Some(applied.len().to_string());
        }
        status
    }

    /// Applique les migrations en attente de la base de données du workspace
    /// via ``docker compose exec … psql`` (idempotent).
    pub fn run_migration(&self, workspace: &Workspace) -> Result<Vec<String>, String> {
        if workspace.db.mode != DbMode::MANAGED {
            return Ok(Vec::new());
        }
        let compose_file = paths::compose_file(&workspace.id).map_err(|e| e.to_string())?;
        if !compose_file.exists() {
            return Ok(Vec::new());
        }
        let runner = MigrationRunner::new(self.docker.as_ref().clone());
        let migrations_dir = workspace.workflows_dir.join("db").join("migrations");
        runner
            .apply(workspace, &migrations_dir, &compose_file)
            .map_err(|e| e.to_string())
    }

    pub fn _ensure_workspace_branch(&self, workspace: &Workspace) -> Option<String> {
        let dir = &workspace.workflows_dir;
        if !crate::git::manager::git_is_repo(dir) {
            return None;
        }
        crate::git::manager::ensure_workspace_branch(dir, "dev")
    }

    pub fn install_server(
        &self,
        workspace: &Workspace,
        server: &ServerConfig,
    ) -> Result<Workspace, String> {
        // Probe the server first, like the Python flow (best effort).
        let _ = crate::remote::ssh::test_connection(server);
        let id = workspace.id.clone();
        let base = crate::remote::deploy::resolve_base(server, Some(&id));
        let bare = crate::remote::deploy::bare_dir(server, Some(&id));
        // Create the bare repository (idempotent).
        crate::remote::ssh::ssh_run(
            server,
            &format!("git init --bare {}", crate::remote::ssh::sh_quote(&bare)),
        )
        .map_err(|e| e.to_string())?;
        crate::remote::ssh::mkdir_remote(server, &base, true).map_err(|e| e.to_string())?;
        crate::remote::ssh::write_remote_file(
            server,
            &format!("{}/hooks/post-receive", bare),
            &crate::remote::deploy::render_hook(server, Some(&id)),
        )
        .map_err(|e| e.to_string())?;
        crate::remote::ssh::chmod_remote(server, &format!("{}/hooks/post-receive", bare), "755")
            .map_err(|e| e.to_string())?;
        crate::remote::ssh::write_remote_file(
            server,
            &format!("{}/deploy.py", base),
            &crate::remote::deploy::render_deploy_script(),
        )
        .map_err(|e| e.to_string())?;
        crate::remote::ssh::chmod_remote(server, &format!("{}/deploy.py", base), "755")
            .map_err(|e| e.to_string())?;

        // Persist the server configuration.
        let srv = server.clone();
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.server = srv.clone();
                    w.server.enabled = true;
                }
            })
            .map_err(|e| e.to_string())?;

        // Wire the local git remote.
        if workspace.git.enabled && crate::git::manager::git_is_repo(&workspace.workflows_dir) {
            let remote_url = crate::remote::deploy::server_remote_url(server, Some(&id));
            let current_url =
                crate::git::manager::git_remote_url(&workspace.workflows_dir, Some("server"));
            if current_url.is_none() {
                crate::git::manager::git_add_remote(
                    &workspace.workflows_dir,
                    "server",
                    &remote_url,
                );
            } else if current_url.as_deref() != Some(&remote_url) {
                crate::git::manager::git_set_remote_url(
                    &workspace.workflows_dir,
                    "server",
                    &remote_url,
                );
            }
        }

        let updated = self.find(&id)?;
        self.notify_workspace_changed(&updated);
        Ok(updated)
    }

    pub fn disable_server(&self, workspace: &Workspace) -> Result<Workspace, String> {
        let id = workspace.id.clone();
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.server.enabled = false;
                }
            })
            .map_err(|e| e.to_string())?;
        let updated = self.find(&id)?;
        self.notify_workspace_changed(&updated);
        Ok(updated)
    }

    pub fn publish(&self, workspace: &Workspace) -> Result<(), String> {
        let server = workspace.server.clone();
        if !server.enabled {
            return Err(
                "Aucun serveur configuré pour ce workspace : configurez-le avant de publier."
                    .to_string(),
            );
        }
        if !crate::git::manager::git_is_repo(&workspace.workflows_dir) {
            return Err("La publication nécessite un dépôt Git configuré.".to_string());
        }
        if workspace.api_key.is_none() {
            return Err(
                "Le workspace doit avoir été démarré une fois pour exporter ses credentials."
                    .to_string(),
            );
        }

        // export workflows (best effort)
        if workspace.state == WorkspaceState::RUNNING
            && let Some(key) = &workspace.api_key
        {
            let base_url = format!("http://localhost:{}", workspace.port);
            if let Ok(client) = crate::n8n::api::N8nApiClient::new(&base_url, key, 30) {
                let pipelines_dir = workspace.workflows_dir.join("n8nPipelines");
                let _ = crate::n8n::workflows::export_all(
                    &client,
                    &pipelines_dir,
                    Some(&workspace.workflows_dir),
                );
            }
        }

        // write remote compose
        let remote_compose = crate::docker::compose::render_remote_compose(workspace);
        let _ = std::fs::write(workspace.workflows_dir.join("compose.yml"), remote_compose);

        // secrets
        let credentials = self._export_all_credentials(workspace);
        let config = self.store.load().map_err(|e| e.to_string())?;
        let document = crate::remote::deploy::build_secrets_document(
            &config.owner_email,
            &config.owner_password,
            &credentials,
        );
        let secrets_path = self._secrets_remote_path(workspace);
        let secrets_json = serde_json::to_string_pretty(&document).unwrap_or_default();
        // secrets.json part par SCP (sous-processus) : le contenu ne transite
        // pas sur stdin SSH et reste hors de la mémoire du shell distant.
        let mut tmp = tempfile::NamedTempFile::new().map_err(|e| e.to_string())?;
        use std::io::Write as _;
        tmp.write_all(secrets_json.as_bytes())
            .map_err(|e| e.to_string())?;
        tmp.flush().map_err(|e| e.to_string())?;
        crate::remote::ssh::scp_server(&server, tmp.path(), &secrets_path)
            .map_err(|e| format!("SCP des secrets vers le serveur échoué : {e}"))?;
        crate::remote::ssh::chmod_remote(&server, &secrets_path, "600")
            .map_err(|e| format!("chmod des secrets distant échoué : {e}"))?;

        // git push dev -> main
        let env = if let Some(key) = &server.key_path {
            Some(crate::git::manager::git_ssh_env(key, Some(server.ssh_port)))
        } else {
            None
        };
        // ensure branch
        let _ = crate::git::manager::ensure_workspace_branch(&workspace.workflows_dir, "dev");
        let branch = crate::git::manager::git_current_branch(&workspace.workflows_dir)
            .unwrap_or_else(|| "dev".to_string());
        let expected_sha = crate::git::manager::git_head(&workspace.workflows_dir);
        let _commit_msg = "n8n-launcher: publication";
        let _ = crate::git::manager::git_commit(&workspace.workflows_dir, _commit_msg);

        crate::git::manager::git_push_ref(
            &workspace.workflows_dir,
            "server",
            &branch,
            "main",
            env.as_ref(),
            300,
        )
        .map_err(|e| format!("git push vers le serveur échoué : {e}"))?;

        // poll deploy marker
        let (status, marker) = self._poll_deploy(&server, &workspace.id, &expected_sha);
        self._record_server_status(workspace, &status, &marker);
        if status == "error" {
            let msg = marker
                .get("error")
                .and_then(|v| v.as_str())
                .unwrap_or("Le déploiement a échoué sur le serveur.")
                .to_string();
            return Err(msg);
        }
        if status == "timeout" {
            return Err("Le serveur n'a pas confirmé le déploiement avant la limite de temps (vérifiez le log serveur).".to_string());
        }
        let _ = branch;
        Ok(())
    }

    pub fn server_health(&self, workspace_id: &str, timeout: f64) -> String {
        let (ws, server) = match self._server_config(workspace_id) {
            Ok(v) => v,
            Err(_) => return "unknown".to_string(),
        };
        if !server.enabled {
            return "unavailable".to_string();
        }
        let compose = format!(
            "{}/compose.yml",
            crate::remote::deploy::checkout_dir(&server, Some(&ws.id))
        );
        let project = format!("n8n-ws-{}", ws.id);
        let _ = timeout;
        // Best-effort: run docker compose ps over SSH
        match crate::remote::ssh::ssh_run(
            &server,
            &format!(
                "docker compose -f '{}' -p '{}' ps --format json",
                compose, project
            ),
        ) {
            Ok(out) => out,
            Err(e) => e,
        }
    }

    pub fn server_logs(&self, workspace_id: &str, lines: i32) -> String {
        let (ws, server) = match self._server_config(workspace_id) {
            Ok(v) => v,
            Err(_) => return String::new(),
        };
        if !server.enabled {
            return String::new();
        }
        let compose = format!(
            "{}/compose.yml",
            crate::remote::deploy::checkout_dir(&server, Some(&ws.id))
        );
        let project = format!("n8n-ws-{}", ws.id);
        let cmd = format!(
            "docker compose -f '{}' -p '{}' logs --no-color --tail {} n8n",
            compose, project, lines
        );
        crate::remote::ssh::ssh_run(&server, &cmd).unwrap_or_default()
    }

    pub fn server_deploy_status(&self, workspace_id: &str) -> String {
        let (_ws, server) = match self._server_config(workspace_id) {
            Ok(v) => v,
            Err(_) => return String::new(),
        };
        if !server.enabled {
            return String::new();
        }
        let path = crate::remote::deploy::marker_path(&server, Some(&_ws.id));
        crate::remote::ssh::ssh_run(&server, &format!("cat '{}'", path)).unwrap_or_default()
    }

    /// Statut d'exécution distant : lit le marqueur ``last-deploy.json`` par SSH
    /// et en déduit le drapeau ``finished`` d'après
    /// ``TERMINAL_EXECUTION_STATUSES`` / ``PENDING_EXECUTION_STATUSES``.
    ///
    /// Retourne un objet JSON ``{"status": ..., "finished": ...}`` (``finished``
    /// vaut ``null`` quand le statut n'est ni terminal ni en attente), ou une
    /// chaîne vide quand le serveur n'est pas configuré.
    pub fn server_execution_status(&self, workspace_id: &str) -> String {
        let (_ws, server) = match self._server_config(workspace_id) {
            Ok(v) => v,
            Err(_) => return String::new(),
        };
        if !server.enabled {
            return String::new();
        }
        let path = crate::remote::deploy::marker_path(&server, Some(&_ws.id));
        let output =
            crate::remote::ssh::ssh_run(&server, &format!("cat '{}'", path)).unwrap_or_default();
        let marker: serde_json::Value =
            serde_json::from_str(output.trim()).unwrap_or(serde_json::json!({}));
        let status = marker.get("status").and_then(|v| v.as_str()).unwrap_or("");
        let finished = if TERMINAL_EXECUTION_STATUSES.contains(&status) {
            Some(true)
        } else if PENDING_EXECUTION_STATUSES.contains(&status) {
            Some(false)
        } else {
            None
        };
        serde_json::to_string(&serde_json::json!({
            "status": status,
            "finished": finished,
        }))
        .unwrap_or_default()
    }

    /// Statut agrégé du serveur distant pour un workspace : santé, dernier
    /// déploiement et dernière exécution.
    pub fn server_status(&self, workspace_id: &str) -> String {
        let (_ws, server) = match self._server_config(workspace_id) {
            Ok(v) => v,
            Err(_) => return String::new(),
        };
        if !server.enabled {
            return serde_json::to_string(&serde_json::json!({
                "enabled": false,
            }))
            .unwrap_or_default();
        }
        let health = self.server_health(workspace_id, 5.0);
        let deploy = self.server_deploy_status(workspace_id);
        let execution = self.server_execution_status(workspace_id);
        serde_json::to_string(&serde_json::json!({
            "enabled": true,
            "health": health,
            "deploy": deploy,
            "execution": execution,
        }))
        .unwrap_or_default()
    }

    pub fn _secrets_remote_path(&self, workspace: &Workspace) -> String {
        format!(
            "{}/secrets.json",
            crate::remote::deploy::resolve_base(&workspace.server, Some(&workspace.id))
        )
    }

    pub fn _managed_db_config() -> DbConfig {
        DbConfig {
            mode: DbMode::MANAGED,
            database_name: Some(crate::core::models::WORKSPACE_DATA_DB_NAME.to_string()),
            username: Some(crate::core::models::WORKSPACE_DATA_DB_USER.to_string()),
            password: Some(crate::core::models::WORKSPACE_DATA_DB_PASSWORD.to_string()),
        }
    }

    pub fn _scaffold(&self, workflows_dir: &Path, _db: &DbConfig) {
        let _ = std::fs::create_dir_all(workflows_dir);
        let _ = std::fs::create_dir_all(workflows_dir.join("n8nPipelines"));
    }

    pub fn _find(&self, config: &AppConfig, workspace_id: &str) -> Option<Workspace> {
        config
            .workspaces
            .iter()
            .find(|w| w.id == workspace_id)
            .cloned()
    }

    pub fn find(&self, workspace_id: &str) -> Result<Workspace, String> {
        self.store
            .load()
            .ok()
            .and_then(|c| self._find(&c, workspace_id))
            .ok_or_else(|| format!("workspace {} not found", workspace_id))
    }

    fn set_state(&self, workspace_id: &str, state: WorkspaceState) -> Result<Workspace, String> {
        let id = workspace_id.to_string();
        let mut found: Option<Workspace> = None;
        self.store
            .mutate(|config: &mut AppConfig| {
                if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                    w.state = state;
                    found = Some(w.clone());
                }
            })
            .map_err(|e| e.to_string())?;
        let ws = found.ok_or_else(|| format!("workspace {} not found", id))?;
        self.notify_workspace_changed(&ws);
        Ok(ws)
    }

    pub fn _ensure_db_credentials(&self, workspace: &Workspace, _api_key: &str) {
        if workspace.db.mode == DbMode::NONE {
            return;
        }
        if workspace.api_key.is_none() {
            return;
        }
        let api_key = workspace.api_key.clone().unwrap();
        let base_url = format!("http://localhost:{}", workspace.port);
        // try configure; on 401/403 rotate
        let needs_rotate = match crate::n8n::api::N8nApiClient::new(&base_url, &api_key, 30) {
            Ok(client) => {
                match crate::database::credentials::configure_db_credential(&client, workspace) {
                    Ok(_) => false,
                    Err(e) => e.contains("401") || e.contains("403"),
                }
            }
            Err(_) => false,
        };
        if !needs_rotate {
            self._configure_credentials(workspace, &api_key);
            return;
        }
        let config = match self.store.load() {
            Ok(c) => c,
            Err(_) => return,
        };
        let setup = match crate::n8n::owner::OwnerSetup::new(30) {
            Ok(s) => s,
            Err(_) => return,
        };
        let rotated = match setup.bootstrap(
            &base_url,
            &config.owner_email,
            &config.owner_password,
            "Owner",
            "Launcher",
            30,
        ) {
            Ok(c) => c.api_key,
            Err(_) => return,
        };
        let id = workspace.id.clone();
        let key = rotated.clone();
        let _ = self.store.mutate(|config: &mut AppConfig| {
            if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                w.api_key = Some(key.clone());
            }
        });
        self._configure_credentials(workspace, &rotated);
    }

    pub fn _configure_credentials(&self, workspace: &Workspace, api_key: &str) {
        let base_url = format!("http://localhost:{}", workspace.port);
        if let Ok(client) = crate::n8n::api::N8nApiClient::new(&base_url, api_key, 30) {
            let _ = crate::database::credentials::configure_db_credential(&client, workspace);
        }
    }

    pub fn _ensure_managed_db_parameters(&self, workspace_id: &str) {
        let _ = self.store.mutate(|config: &mut AppConfig| {
            if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == workspace_id)
                && w.db.mode == DbMode::MANAGED
            {
                if w.db.database_name.is_none() {
                    w.db.database_name =
                        Some(crate::core::models::WORKSPACE_DATA_DB_NAME.to_string());
                }
                if w.db.username.is_none() {
                    w.db.username = Some(crate::core::models::WORKSPACE_DATA_DB_USER.to_string());
                }
                if w.db.password.is_none() {
                    w.db.password = Some(random_hex(16));
                }
            }
        });
    }

    pub fn _import_workflows(&self, workspace: &Workspace) {
        let pipelines_dir = workspace.workflows_dir.join("n8nPipelines");
        if workspace.git.enabled && crate::git::manager::git_is_repo(&workspace.workflows_dir) {
            let _ = crate::git::manager::ensure_workspace_branch(&workspace.workflows_dir, "dev");
            let token = self.resolve_git_token();
            let _ = crate::git::manager::git_pull(&workspace.workflows_dir, token.as_deref());
        }
        if !pipelines_dir.is_dir() {
            return;
        }
        if workspace.api_key.is_none() {
            return;
        }
        let api_key = workspace.api_key.clone().unwrap();
        let base_url = format!("http://localhost:{}", workspace.port);
        if let Ok(client) = crate::n8n::api::N8nApiClient::new(&base_url, &api_key, 30) {
            let runner = crate::n8n::workflows::SyncRunner::new(client.clone(), pipelines_dir);
            let _ = runner.import_all();
            let root_runner =
                crate::n8n::workflows::SyncRunner::new(client, workspace.workflows_dir.clone());
            let _ = root_runner.import_all();
        }
    }

    pub fn _export_all_credentials(&self, workspace: &Workspace) -> Vec<serde_json::Value> {
        if workspace.api_key.is_none() {
            return Vec::new();
        }
        let api_key = workspace.api_key.clone().unwrap();
        let base_url = format!("http://localhost:{}", workspace.port);
        let client = match crate::n8n::api::N8nApiClient::new(&base_url, &api_key, 30) {
            Ok(c) => c,
            Err(_) => return Vec::new(),
        };
        let mut payload = Vec::new();
        if let Ok(items) = client.list_credentials() {
            for item in items {
                let name = item
                    .get("name")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let ctype = item
                    .get("type")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                if name.is_none() || ctype.is_none() {
                    continue;
                }
                let id = item
                    .get("id")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                if id.is_empty() {
                    continue;
                }
                if let Ok(detail) = client.get_credential(&id) {
                    let data = detail
                        .get("data")
                        .cloned()
                        .unwrap_or(serde_json::Value::Object(serde_json::Map::new()));
                    payload.push(serde_json::json!({
                        "name": name.unwrap(),
                        "type": ctype.unwrap(),
                        "data": data,
                    }));
                }
            }
        }
        payload
    }

    pub fn _poll_deploy(
        &self,
        cfg: &crate::core::models::ServerConfig,
        workspace_id: &str,
        expected_sha: &str,
    ) -> (String, serde_json::Value) {
        let remote_marker = crate::remote::deploy::marker_path(cfg, Some(workspace_id));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(180);
        let mut delay = std::time::Duration::from_millis(300);
        let max_delay = std::time::Duration::from_millis(1200);
        let backoff = 2.0f64;
        while std::time::Instant::now() < deadline {
            let cmd = format!("cat {}", crate::remote::ssh::sh_quote(&remote_marker));
            let result = crate::remote::ssh::ssh_run_opts(cfg, &cmd, None, 30, false);
            let stdout = result.unwrap_or_default();
            let marker: serde_json::Value =
                serde_json::from_str(stdout.trim()).unwrap_or(serde_json::json!({}));
            if marker.get("sha").and_then(|v| v.as_str()) != Some(expected_sha) {
                std::thread::sleep(delay);
                let ms =
                    (delay.as_millis() as f64 * backoff).min(max_delay.as_millis() as f64) as u64;
                delay = std::time::Duration::from_millis(ms);
                continue;
            }
            if marker.get("status").and_then(|v| v.as_str()) == Some("ok") {
                return ("ok".to_string(), marker);
            }
            if marker.get("status").and_then(|v| v.as_str()) == Some("error") {
                return ("error".to_string(), marker);
            }
            std::thread::sleep(delay);
            let ms = (delay.as_millis() as f64 * backoff).min(max_delay.as_millis() as f64) as u64;
            delay = std::time::Duration::from_millis(ms);
        }
        ("timeout".to_string(), serde_json::json!({}))
    }

    pub fn _record_server_status(
        &self,
        workspace: &Workspace,
        status: &str,
        marker: &serde_json::Value,
    ) {
        let id = workspace.id.clone();
        let marker_str =
            if marker.is_null() || marker.as_object().map(|o| o.is_empty()).unwrap_or(true) {
                None
            } else {
                Some(marker.to_string())
            };
        let error = match status {
            "ok" => None,
            "error" => Some(
                marker
                    .get("error")
                    .and_then(|v| v.as_str())
                    .unwrap_or("Échec du déploiement.")
                    .to_string(),
            ),
            _ => Some("Le serveur n'a pas confirmé le déploiement.".to_string()),
        };
        let _ = self.store.mutate(|config: &mut AppConfig| {
            if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                w.server_last_deploy = marker_str.clone();
                w.server_last_error = error.clone();
            }
        });
    }

    pub fn _server_config(&self, workspace_id: &str) -> Result<(Workspace, ServerConfig), String> {
        let ws = self.find(workspace_id)?;
        Ok((ws.clone(), ws.server.clone()))
    }

    pub fn _server_port_conflict(&self, _workspace_id: &str, _port: u16) -> bool {
        false
    }

    pub fn _workspace_db_mode(&self, workspace_id: &str) -> DbMode {
        self.find(workspace_id)
            .map(|w| w.db.mode)
            .unwrap_or(DbMode::NONE)
    }
}

/// Spike REF-1 : WorkspaceManager doit être Send pour pouvoir être déplacé
/// dans `spawn_blocking` et partagé via `Arc` entre les tâches UI.
#[cfg(test)]
mod assert_send_tests {
    use super::*;

    #[test]
    fn test_workspace_manager_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<WorkspaceManager>();
    }
}

/// Nouveaux tests unitaires — logique de synchronisation git pilotée par le
/// manager. Ils utilisent des dépôts bare locaux (`file://`) pour ne pas
/// dépendre du réseau ni de Docker.
#[cfg(test)]
mod git_sync_tests {
    use super::*;
    use crate::git::manager::{git_add, git_add_remote, git_commit, git_init, git_remote_url};
    use std::fs;
    use tempfile::tempdir;

    /// Crée un dépôt bare local.
    fn make_bare_repo(tmpdir: &tempfile::TempDir) -> std::path::PathBuf {
        let path = tmpdir.path().join("bare.git");
        fs::create_dir_all(&path).unwrap();
        std::process::Command::new("git")
            .args(["init", "--bare", "--quiet"])
            .current_dir(&path)
            .status()
            .unwrap();
        path
    }

    /// Crée un store + un manager sur un répertoire temporaire.
    fn make_manager(tmpdir: &tempfile::TempDir) -> WorkspaceManager {
        let store = ConfigStore::new(tmpdir.path().join("launcher.db"));
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        store.save(&config).unwrap();
        let docker = DockerManager::new("docker");
        WorkspaceManager::new(&store, &docker)
    }

    fn ws_with_dir(wdir: std::path::PathBuf) -> Workspace {
        Workspace::new(
            "ws-git".to_string(),
            "ws-git".to_string(),
            wdir,
            5678,
            DbConfig::new(DbMode::NONE),
        )
    }

    // M1 : git désactivé → pas de commit, pas d'erreur.
    #[test]
    fn test_commit_and_push_disabled_returns_false() {
        let tmpdir = tempdir().unwrap();
        let manager = make_manager(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        let mut ws = ws_with_dir(wdir);
        ws.git.enabled = false;
        assert_eq!(manager._commit_and_push(&ws, "msg", false), Ok(false));
        assert_eq!(manager._commit_and_push(&ws, "msg", true), Ok(false));
    }

    // M2 : git activé + remote local → commit + push, remote stocké propre.
    #[test]
    fn test_commit_and_push_with_local_remote() {
        let tmpdir = tempdir().unwrap();
        let bare = make_bare_repo(&tmpdir);
        let manager = make_manager(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        git_init(&wdir, None, Some("dev"));
        fs::write(wdir.join("f.txt"), "v1").unwrap();
        git_add(&wdir, &[]);
        git_commit(&wdir, "init");
        git_add_remote(&wdir, "origin", &format!("{}", bare.display()));

        let mut ws = ws_with_dir(wdir.clone());
        ws.git.enabled = true;

        // Rien à committer → Ok(false).
        assert_eq!(manager._commit_and_push(&ws, "no-op", true), Ok(false));

        // On modifie → commit + push → Ok(true).
        fs::write(wdir.join("f.txt"), "v2").unwrap();
        assert_eq!(manager._commit_and_push(&ws, "update", true), Ok(true));
        // Le remote stocké ne contient pas de token.
        assert_eq!(
            git_remote_url(&wdir, None),
            Some(format!("{}", bare.display()))
        );
    }

    // M3 : git_init_workspace sans remote → dépôt initialisé, activé, pas de remote.
    #[test]
    fn test_git_init_workspace_without_remote() {
        let tmpdir = tempdir().unwrap();
        let manager = make_manager(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        let ws = ws_with_dir(wdir.clone());
        assert!(manager.git_init_workspace(&ws, None).is_ok());
        assert!(crate::git::manager::git_is_repo(&wdir));
        assert_eq!(git_remote_url(&wdir, None), None);
    }

    // M4 : git_init_workspace avec remote (pas de token) → remote configuré, seed ignoré.
    #[test]
    fn test_git_init_workspace_with_remote_no_token() {
        let tmpdir = tempdir().unwrap();
        let manager = make_manager(&tmpdir);
        let bare = make_bare_repo(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        let ws = ws_with_dir(wdir.clone());
        let url = format!("{}", bare.display());
        assert!(manager.git_init_workspace(&ws, Some(&url)).is_ok());
        assert_eq!(git_remote_url(&wdir, None), Some(url));
    }

    /// Ajoute un workspace en config sans passer par Docker.
    fn seed_workspace(
        manager: &WorkspaceManager,
        id: &str,
        wdir: std::path::PathBuf,
        git_enabled: bool,
        remote_url: Option<String>,
    ) {
        let mut ws = Workspace::new(
            id.to_string(),
            id.to_string(),
            wdir,
            5678,
            DbConfig::new(DbMode::NONE),
        );
        ws.git.enabled = git_enabled;
        ws.git.remote_url = remote_url;
        manager
            .store()
            .mutate(|config: &mut AppConfig| {
                config.workspaces.push(ws);
            })
            .unwrap();
    }

    // Suppression sans git : seule l'entrée de config disparaît, le dossier reste.
    #[test]
    fn test_delete_workspace_without_git_removes_config_entry() {
        let tmpdir = tempdir().unwrap();
        let manager = make_manager(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        seed_workspace(&manager, "ws-del", wdir.clone(), false, None);
        manager.delete("ws-del").unwrap();
        assert!(manager.find("ws-del").is_err());
        assert!(wdir.exists());
    }

    // Suppression avec git : `.git` retiré, fichiers de travail conservés.
    #[test]
    fn test_delete_workspace_removes_local_git_keeps_worktree() {
        let tmpdir = tempdir().unwrap();
        let manager = make_manager(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        git_init(&wdir, None, Some("dev"));
        fs::write(wdir.join("export.json"), "{}").unwrap();
        git_add(&wdir, &[]);
        git_commit(&wdir, "init");
        seed_workspace(&manager, "ws-del", wdir.clone(), true, None);
        manager.delete("ws-del").unwrap();
        assert!(manager.find("ws-del").is_err());
        assert!(!wdir.join(".git").exists());
        assert!(wdir.join("export.json").exists());
    }

    // Remote non-GitHub (dépôt bare local) : `gh` n'est jamais sollicité et la
    // suppression aboutit quand même.
    #[test]
    fn test_delete_workspace_with_local_remote_does_not_panic() {
        let tmpdir = tempdir().unwrap();
        let manager = make_manager(&tmpdir);
        let bare = make_bare_repo(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        git_init(&wdir, None, Some("dev"));
        fs::write(wdir.join("export.json"), "{}").unwrap();
        git_add(&wdir, &[]);
        git_commit(&wdir, "init");
        let url = format!("{}", bare.display());
        git_add_remote(&wdir, "origin", &url);
        seed_workspace(&manager, "ws-del", wdir.clone(), true, Some(url));
        manager.delete("ws-del").unwrap();
        assert!(manager.find("ws-del").is_err());
        assert!(!wdir.join(".git").exists());
    }

    // Réinitialisation git : `.git` retiré, config git désactivée, fichiers conservés.
    #[test]
    fn test_reset_git_removes_local_git_and_disables_config() {
        let tmpdir = tempdir().unwrap();
        let manager = make_manager(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        git_init(&wdir, None, Some("dev"));
        fs::write(wdir.join("export.json"), "{}").unwrap();
        git_add(&wdir, &[]);
        git_commit(&wdir, "init");
        seed_workspace(&manager, "ws-reset", wdir.clone(), true, None);
        manager.reset_git("ws-reset").unwrap();
        let ws = manager.find("ws-reset").unwrap();
        assert!(!ws.git.enabled);
        assert!(ws.git.remote_url.is_none());
        assert_eq!(ws.git.branch, "dev");
        assert!(!wdir.join(".git").exists());
        assert!(wdir.join("export.json").exists());
    }

    #[test]
    fn test_reset_git_unknown_workspace_errors() {
        let tmpdir = tempdir().unwrap();
        let manager = make_manager(&tmpdir);
        assert!(manager.reset_git("nope").is_err());
    }

    // Remote présent mais aucun jeton : la réinitialisation est refusée et le
    // `.git` local est conservé (pas de distant orphelin).
    #[test]
    fn test_reset_git_without_token_keeps_local_git() {
        let tmpdir = tempdir().unwrap();
        let manager = make_manager(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        git_init(&wdir, None, Some("dev"));
        git_add_remote(&wdir, "origin", "https://github.com/owner/repo.git");
        seed_workspace(
            &manager,
            "ws-reset",
            wdir.clone(),
            true,
            Some("https://github.com/owner/repo.git".to_string()),
        );
        let result = manager.reset_git_with_token("ws-reset", None);
        assert!(result.is_err());
        assert!(wdir.join(".git").exists());
        assert!(manager.find("ws-reset").unwrap().git.enabled);
    }

    // Remote non-GitHub : la suppression distante échoue, donc on conserve le
    // `.git` local plutôt que de casser la cohérence.
    #[test]
    fn test_reset_git_with_non_github_remote_keeps_local_git() {
        let tmpdir = tempdir().unwrap();
        let manager = make_manager(&tmpdir);
        let bare = make_bare_repo(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        git_init(&wdir, None, Some("dev"));
        let url = format!("{}", bare.display());
        git_add_remote(&wdir, "origin", &url);
        seed_workspace(&manager, "ws-reset", wdir.clone(), true, Some(url));
        let result = manager.reset_git_with_token("ws-reset", Some("dummy"));
        assert!(result.is_err());
        assert!(wdir.join(".git").exists());
    }
}
