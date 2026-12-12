//! Tests d'intégration de la synchronisation Git.
//!
//! Ces tests utilisent exclusivement des dépôts bare locaux (`file://`) afin de
//! ne dépendre ni du réseau, ni d'un serveur distant, ni de Docker. Ils sont
//! auto-skip si le binaire `git` est absent.

use n8n_launcher::core::config::ConfigStore;
use n8n_launcher::core::models::{AppConfig, DbConfig, DbMode, Workspace};
use n8n_launcher::docker::manager::DockerManager;
use n8n_launcher::git::manager;
use n8n_launcher::workspaces::manager::WorkspaceManager;
use std::fs;
use std::process::Command;
use tempfile::tempdir;

fn git_available() -> bool {
    Command::new("git").arg("--version").output().is_ok()
}

fn make_bare_repo(tmpdir: &tempfile::TempDir) -> std::path::PathBuf {
    let path = tmpdir.path().join("bare.git");
    fs::create_dir_all(&path).unwrap();
    let _ = Command::new("git")
        .args(["init", "--bare", "--quiet"])
        .current_dir(&path)
        .status();
    path
}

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

// I1 : cycle complet — init avec remote bare, commit, push, le remote reçoit le commit.
#[test]
fn test_git_init_and_sync_cycle() {
    if !git_available() {
        eprintln!("git non disponible: skip");
        return;
    }
    let tmpdir = tempdir().unwrap();
    let bare = make_bare_repo(&tmpdir);
    let manager = make_manager(&tmpdir);

    let wdir = tmpdir.path().join("ws");
    let ws = Workspace::new(
        "ws".to_string(),
        "ws".to_string(),
        wdir.clone(),
        5678,
        DbConfig::new(DbMode::NONE),
    );
    assert!(
        manager
            .git_init_workspace(&ws, Some(&format!("{}", bare.display())))
            .is_ok()
    );
    assert!(manager::git_is_repo(&wdir));

    // Modifier, committer, pousser.
    fs::write(wdir.join("file.txt"), "v1").unwrap();
    manager::git_add(&wdir, &[]);
    manager::git_commit(&wdir, "add file");
    let _ = manager::git_push(&wdir, None);

    // Le bare a HEAD->master (inexistant) et refs/heads/dev : pointez HEAD sur dev.
    let _ = Command::new("git")
        .args(["symbolic-ref", "HEAD", "refs/heads/dev"])
        .current_dir(&bare)
        .status();

    // Cloner le remote permet de vérifier que le commit a bien été poussé.
    let clone_dir = tmpdir.path().join("clone");
    manager::git_clone(&format!("{}", bare.display()), &clone_dir);
    assert!(clone_dir.join("file.txt").exists());
}

// I3 : clone et pull_new_repo depuis un dépôt bare local.
#[test]
fn test_git_clone_and_pull_new_repo_from_bare() {
    if !git_available() {
        eprintln!("git non disponible: skip");
        return;
    }
    let tmpdir = tempdir().unwrap();
    let bare = make_bare_repo(&tmpdir);

    // Dépôt source avec un commit, push vers le bare.
    let src = tmpdir.path().join("src");
    fs::create_dir_all(&src).unwrap();
    manager::git_init(&src, None, Some("dev"));
    fs::write(src.join("file.txt"), "content").unwrap();
    manager::git_add(&src, &[]);
    manager::git_commit(&src, "init");
    manager::git_add_remote(&src, "origin", &format!("{}", bare.display()));
    let _ = manager::git_push(&src, None);
    let _ = Command::new("git")
        .args(["symbolic-ref", "HEAD", "refs/heads/dev"])
        .current_dir(&bare)
        .status();

    // git_clone.
    let dest = tmpdir.path().join("dest");
    manager::git_clone(&format!("{}", bare.display()), &dest);
    assert!(dest.join("file.txt").exists());
    assert!(manager::git_is_repo(&dest));

    // git_pull_new_repo avec branche explicite.
    let dest2 = tmpdir.path().join("dest2");
    manager::git_pull_new_repo(&format!("{}", bare.display()), &dest2, Some("dev"));
    assert!(dest2.join("file.txt").exists());
    assert!(manager::git_is_repo(&dest2));
}
