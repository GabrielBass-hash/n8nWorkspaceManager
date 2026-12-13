//! Fixtures de test partagées pour éliminer le boilerplate dupliqué
//! dans les tests de `workspaces/manager.rs`, `integration_tests.rs`,
//! `git_cleanup_integration.rs`, `git_integration.rs`, etc.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::core::config::ConfigStore;
use crate::core::models::{AppConfig, DbConfig, DbMode, Workspace};
use crate::docker::manager::DockerManager;
use crate::git::manager::{git_add, git_add_remote, git_commit, git_init};
use crate::workspaces::manager::WorkspaceManager;
use tempfile::TempDir;

/// Crée un `ConfigStore` vide sur un répertoire temporaire.
pub fn make_store<P: AsRef<Path>>(tmpdir: P) -> ConfigStore {
    ConfigStore::new(tmpdir.as_ref().join("launcher.db"))
}

/// Crée un store + un `WorkspaceManager` sur un répertoire temporaire,
/// avec un config par défaut (owner, mot de passe, workdir).
///
/// C'est le setup utilisé par la quasi-totalité des tests de
/// `workspaces::manager` (dupliqué ~20 fois avant cette factorisation).
pub fn make_manager(tmpdir: &TempDir) -> WorkspaceManager {
    integration_make_manager(tmpdir, "docker")
}

/// Crée un `WorkspaceManager` avec un binaire docker arbitraire (utile pour
/// les tests d'intégration qui veulent un docker volontairement absent).
pub fn integration_make_manager(tmpdir: &TempDir, docker_path: &str) -> WorkspaceManager {
    let store = ConfigStore::new(tmpdir.path().join("launcher.db"));
    let config = AppConfig::new(
        "owner@example.com".to_string(),
        "Password123".to_string(),
        tmpdir.path().join("work"),
    );
    store.save(&config).unwrap();
    let docker = DockerManager::new(docker_path);
    WorkspaceManager::new(&store, &docker)
}

/// Macro de commodité : crée un store + un `WorkspaceManager` sur un
/// répertoire temporaire avec un config par défaut, et retourne le couple
/// `(manager, tmpdir)` afin que le test conserve l'accès au répertoire
/// (pour les assertions sur `path.exists()`, les chemins de workspace, …).
///
/// Équivalent à :
/// ```ignore
/// let tmpdir = tempfile::tempdir().unwrap();
/// let manager = make_manager(&tmpdir);
/// ```
#[macro_export]
macro_rules! test_manager {
    () => {{
        let tmpdir = tempfile::tempdir().unwrap();
        let store = ConfigStore::new(tmpdir.path().join("launcher.db"));
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        store.save(&config).unwrap();
        let docker = DockerManager::new("docker");
        (WorkspaceManager::new(&store, &docker), tmpdir)
    }};
}

/// Crée un workspace par défaut sur `wdir`.
pub fn ws_with_dir(wdir: PathBuf) -> Workspace {
    Workspace::new(
        "ws-git".to_string(),
        "ws-git".to_string(),
        wdir,
        5678,
        DbConfig::new(DbMode::NONE),
    )
}

/// Crée un dépôt git bare sur `tmpdir` pour servir de remote local.
pub fn make_bare_repo(tmpdir: &TempDir) -> PathBuf {
    let path = tmpdir.path().join("bare.git");
    std::fs::create_dir_all(&path).unwrap();
    std::process::Command::new("git")
        .args(["init", "--bare", "--quiet"])
        .current_dir(&path)
        .status()
        .unwrap();
    path
}

/// Crée un dépôt git de travail (non bare) avec un premier commit.
pub fn make_work_repo(tmpdir: &TempDir) -> PathBuf {
    let path = tmpdir.path().join("work.git");
    std::fs::create_dir_all(&path).unwrap();
    git_init(&path, None, Some("dev"));
    std::fs::write(path.join("README.md"), "# initial\n").unwrap();
    git_add(&path, &["."]);
    git_commit(&path, "initial");
    path
}

/// Initialise un dépôt git sur `path` avec la branche `dev` et un remote
/// nommé `origin` pointant vers `bare_url`.
pub fn init_workspace_with_remote(path: &Path, bare_url: &str) {
    std::fs::create_dir_all(path).unwrap();
    git_init(path, None, Some("dev"));
    git_add_remote(path, "origin", bare_url);
}

/// Seme un workspace git (dépôt de travail + premier commit + export.json)
/// dans le store du manager, avec un remote optionnel. Utilisé par les tests
/// d'intégration de nettoyage/git.
pub fn integration_seed_git_workspace(
    manager: &WorkspaceManager,
    id: &str,
    wdir: &Path,
    remote: Option<&str>,
) {
    std::fs::create_dir_all(wdir).unwrap();
    git_init(wdir, None, Some("dev"));
    std::fs::write(wdir.join("export.json"), "{\"name\":\"wf\"}").unwrap();
    git_add(wdir, &[]);
    git_commit(wdir, "init");
    if let Some(url) = remote {
        git_add_remote(wdir, "origin", url);
    }
    let mut ws = Workspace::new(
        id.to_string(),
        id.to_string(),
        wdir.to_path_buf(),
        5678,
        DbConfig::new(DbMode::NONE),
    );
    ws.git.enabled = true;
    ws.git.remote_url = remote.map(|s| s.to_string());
    manager
        .store()
        .mutate(|config: &mut AppConfig| {
            config.workspaces.push(ws);
        })
        .unwrap();
}

/// Helper pour itérer sur plusieurs valeurs de `DbMode`.
pub const ALL_DB_MODES: [DbMode; 2] = [DbMode::NONE, DbMode::MANAGED];

/// Crée une `HashMap` de routes pour un mock serveur HTTP à partir de
/// paires `chemin -> corps` (toutes en statut 200).
pub fn mock_routes(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}
