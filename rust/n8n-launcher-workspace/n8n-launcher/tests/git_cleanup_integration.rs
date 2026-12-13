//! Integration tests for git cleanup on workspace delete / reset.
//!
//! No Docker daemon is required: the manager is built with a deliberately
//! missing `docker` binary, so the lifecycle steps are best-effort no-ops.
//! These tests exercise the real `ConfigStore` and the real git binary.

use n8n_launcher::core::models::{AppConfig, DbConfig, DbMode, Workspace};
use n8n_launcher::test_support::test_fixtures::{
    integration_make_manager, integration_seed_git_workspace,
};
use tempfile::tempdir;

#[test]
fn test_delete_workspace_removes_local_git_keeps_worktree() {
    let tmpdir = tempdir().unwrap();
    let manager = integration_make_manager(&tmpdir, "/definitely/missing/docker");
    let wdir = tmpdir.path().join("ws");
    integration_seed_git_workspace(&manager, "ws-del", &wdir, None);

    manager.delete("ws-del").unwrap();

    assert!(manager.find("ws-del").is_err(), "config entry removed");
    assert!(!wdir.join(".git").exists(), ".git removed");
    assert!(wdir.join("export.json").exists(), "work files kept");
}

#[test]
fn test_delete_workspace_without_git_leaves_files_intact() {
    let tmpdir = tempdir().unwrap();
    let manager = integration_make_manager(&tmpdir, "/definitely/missing/docker");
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
    let manager = integration_make_manager(&tmpdir, "/definitely/missing/docker");
    let wdir = tmpdir.path().join("ws");
    integration_seed_git_workspace(&manager, "ws-reset", &wdir, None);

    manager.reset_git("ws-reset").unwrap();

    let ws = manager.find("ws-reset").unwrap();
    assert!(!ws.git.enabled);
    assert!(ws.git.remote_url.is_none());
    assert_eq!(ws.git.branch, "dev");
    assert!(!wdir.join(".git").exists());
    assert!(wdir.join("export.json").exists());
}
