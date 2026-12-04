//! Integration tests for git cleanup on workspace delete / reset.
//!
//! No Docker daemon is required: the manager is built with a deliberately
//! missing `docker` binary, so the lifecycle steps are best-effort no-ops.
//! These tests exercise the real `ConfigStore` and the real git binary.

use n8n_launcher::core::config::ConfigStore;
use n8n_launcher::core::models::{AppConfig, DbConfig, DbMode, Workspace};
use n8n_launcher::docker::manager::DockerManager;
use n8n_launcher::git;
use n8n_launcher::workspaces::manager::WorkspaceManager;
use tempfile::tempdir;

fn make_manager(tmpdir: &tempfile::TempDir) -> WorkspaceManager {
    let store = ConfigStore::new(tmpdir.path().join("launcher.db"));
    let config = AppConfig::new(
        "owner@example.com".to_string(),
        "Password123".to_string(),
        tmpdir.path().join("work"),
    );
    store.save(&config).unwrap();
    let docker = DockerManager::new("/definitely/missing/docker");
    WorkspaceManager::new(&store, &docker)
}

/// Crée un workspace git avec un fichier de travail et, si fourni, un remote.
fn seed_git_workspace(
    manager: &WorkspaceManager,
    id: &str,
    wdir: &std::path::Path,
    remote: Option<&str>,
) {
    std::fs::create_dir_all(wdir).unwrap();
    git::git_init(wdir, None, Some("dev"));
    std::fs::write(wdir.join("export.json"), "{\"name\":\"wf\"}").unwrap();
    git::git_add(wdir, &[]);
    git::git_commit(wdir, "init");
    if let Some(url) = remote {
        git::git_add_remote(wdir, "origin", url);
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

#[test]
fn test_delete_workspace_removes_local_git_keeps_worktree() {
    let tmpdir = tempdir().unwrap();
    let manager = make_manager(&tmpdir);
    let wdir = tmpdir.path().join("ws");
    seed_git_workspace(&manager, "ws-del", &wdir, None);

    manager.delete("ws-del").unwrap();

    assert!(manager.find("ws-del").is_err(), "config entry removed");
    assert!(!wdir.join(".git").exists(), ".git removed");
    assert!(wdir.join("export.json").exists(), "work files kept");
}

#[test]
fn test_delete_workspace_without_git_leaves_files_intact() {
    let tmpdir = tempdir().unwrap();
    let manager = make_manager(&tmpdir);
    let wdir = tmpdir.path().join("ws");
    std::fs::create_dir_all(&wdir).unwrap();
    std::fs::write(wdir.join("export.json"), "{}").unwrap();
    let ws = Workspace::new(
        "ws-plain".to_string(),
        "ws-plain".to_string(),
        wdir.clone(),
        5678,
        DbConfig::new(DbMode::NONE),
    );
    manager
        .store()
        .mutate(|config: &mut AppConfig| {
            config.workspaces.push(ws);
        })
        .unwrap();

    manager.delete("ws-plain").unwrap();

    assert!(manager.find("ws-plain").is_err());
    assert!(wdir.join("export.json").exists());
}

#[test]
fn test_reset_git_removes_local_git_and_disables_config() {
    let tmpdir = tempdir().unwrap();
    let manager = make_manager(&tmpdir);
    let wdir = tmpdir.path().join("ws");
    seed_git_workspace(&manager, "ws-reset", &wdir, None);

    manager.reset_git("ws-reset").unwrap();

    let ws = manager.find("ws-reset").unwrap();
    assert!(!ws.git.enabled);
    assert!(ws.git.remote_url.is_none());
    assert_eq!(ws.git.branch, "dev");
    assert!(!wdir.join(".git").exists());
    assert!(wdir.join("export.json").exists());
}
