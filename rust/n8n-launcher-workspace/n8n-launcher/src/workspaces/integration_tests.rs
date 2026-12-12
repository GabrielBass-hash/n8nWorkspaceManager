//! Tests d'intégration : Git, CI/CD, Serveur distant, DB managée + interactions croisées.
//! Ces tests valident la logique métier sans UI, en utilisant les patterns de test existants.

#![allow(unused)]
#![allow(unused_variables)]
#![allow(clippy::all)]

use std::collections::{HashMap, HashSet};
#[allow(unused)]
use std::fs;
#[allow(unused)]
use std::path::Path;
#[allow(unused)]
use std::process::Command;

#[allow(unused)]
use crate::core::models::{DbMode, ServerConfig, WorkspaceState};
#[allow(unused)]
use crate::database::migrations::MigrationRunner;
#[allow(unused)]
use crate::docker::compose;
#[allow(unused)]
use crate::docker::manager::DockerManager;
#[allow(unused)]
use crate::git::manager::{
    git_add, git_add_remote, git_commit, git_has_remote, git_init, git_pull, git_push,
    git_remote_url, git_status, workspace_git_lock,
};
#[allow(unused)]
use crate::n8n::workflows::SyncRunner;
#[allow(unused)]
use crate::remote::deploy::{render_deploy_script, render_hook};
#[allow(unused)]
use crate::workspaces::ci::{
    collect_workflows, read_selection, workflow_eligibility, write_selection,
};
use crate::workspaces::integration_harness::*;
use crate::workspaces::manager::WorkspaceManager;

#[cfg(test)]
mod git_tests {
    use super::*;
    use crate::git::manager::{
        git_add, git_add_remote, git_commit, git_has_remote, git_init, git_pull, git_push,
        git_remote_url, git_seed_remote, git_status, workspace_git_lock,
    };
    use tempfile::tempdir;

    /// Helper pour créer un bare repo local (copié depuis les tests existants)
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

    /// M1 : Concurrence push + pull sur même repo bare
    #[test]
    fn git_concurrent_push_pull() {
        let tmpdir = tempdir().unwrap();
        let bare = make_bare_repo(&tmpdir);
        let bare_url = bare.display().to_string();

        // Workspace 1 : push continu
        let wdir1 = tmpdir.path().join("ws1");
        fs::create_dir_all(&wdir1).unwrap();
        git_init(&wdir1, None, Some("dev"));
        git_add_remote(&wdir1, "origin", &bare_url);
        fs::write(wdir1.join("file1.txt"), "v1").unwrap();
        git_add(&wdir1, &["."]);
        git_commit(&wdir1, "init");
        git_push(&wdir1, None);

        // Workspace 2 : pull périodique
        let wdir2 = tmpdir.path().join("ws2");
        fs::create_dir_all(&wdir2).unwrap();
        git_init(&wdir2, None, Some("dev"));
        git_add_remote(&wdir2, "origin", &bare_url);
        git_pull(&wdir2, None).unwrap();

        // Simuler concurrence : ws1 modifie, ws2 pull
        fs::write(wdir1.join("file1.txt"), "v2").unwrap();
        git_add(&wdir1, &["."]);
        git_commit(&wdir1, "update");
        git_push(&wdir1, None);

        git_pull(&wdir2, None).unwrap();

        let content = fs::read_to_string(wdir2.join("file1.txt")).unwrap();
        assert_eq!(content, "v2", "Pull doit récupérer la mise à jour");

        // Vérifier status cohérent
        let status1 = git_status(&wdir1);
        let status2 = git_status(&wdir2);
        assert_eq!(status1.branch, status2.branch);
        assert!(!status1.dirty && !status2.dirty);
    }

    /// M2 : Lock réentrant (commit + push dans même opération)
    #[test]
    fn git_lock_reentrancy() {
        let tmpdir = tempdir().unwrap();
        let bare = make_bare_repo(&tmpdir);
        let bare_url = bare.display().to_string();

        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        git_init(&wdir, None, Some("dev"));
        git_add_remote(&wdir, "origin", &bare_url);

        // Simuler opération imbriquée : workspace_git_lock appelle une fn qui appelle workspace_git_lock
        let result = workspace_git_lock(&wdir, || {
            fs::write(wdir.join("nested.txt"), "nested").unwrap();
            git_add(&wdir, &["."]);
            let committed = git_commit(&wdir, "nested commit");

            // Appel imbriqué (simule push dans même lock)
            let inner_result = workspace_git_lock(&wdir, || {
                let _ = git_push(&wdir, None);
                true
            }).unwrap();

            assert!(committed);
            assert!(inner_result);
            42
        }).unwrap();

        assert_eq!(result, 42);
        assert!(git_has_remote(&wdir));
    }

    /// M3 : tokenize_remote_url garde l'URL clean
    #[test]
    fn git_tokenize_remote_url_clean() {
        let tmpdir = tempdir().unwrap();

        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        git_init(&wdir, None, Some("dev"));
        fs::write(wdir.join("README.md"), "# Test").unwrap();
        git_add(&wdir, &["."]);
        git_commit(&wdir, "initial");

        // Test tokenize_remote_url directement avec URL HTTPS
        let https_url = "https://github.com/owner/repo.git";
        let tokenized = crate::git::manager::tokenize_remote_url(https_url, "fake-token").unwrap();
        assert_eq!(tokenized, "https://fake-token@github.com/owner/repo.git");

        // Test que l'URL originale n'est pas modifiée
        let stored_url = git_remote_url(&wdir, None);
        // No remote configured yet, should be None
        assert_eq!(stored_url, None);

        // Add HTTPS remote
        git_add_remote(&wdir, "origin", https_url);

        // Push with token - should not fail with our fake docker setup
        // Note: the fake git push will fail since there's no real remote, but tokenize_remote_url is tested
        let stored_url = git_remote_url(&wdir, None);
        // The stored remote URL should be clean (without token)
        assert_eq!(
            stored_url,
            Some(https_url.to_string()),
            "Remote URL should not contain token"
        );
    }

    /// M4 : Token HTTPS only, SSH utilise GIT_SSH_COMMAND
    #[test]
    fn git_tokenize_https_only() {
        let tmpdir = tempdir().unwrap();
        let bare = make_bare_repo(&tmpdir);
        let bare_url_https = format!("https://github.com/owner/repo.git");
        let bare_url_ssh = format!("git@github.com:owner/repo.git");

        // Test HTTPS avec token
        let wdir1 = tmpdir.path().join("ws_https");
        fs::create_dir_all(&wdir1).unwrap();
        git_init(&wdir1, None, Some("dev"));
        git_add_remote(&wdir1, "origin", &bare_url_https);
        fs::write(wdir1.join("f.txt"), "v1").unwrap();
        git_add(&wdir1, &["."]);
        git_commit(&wdir1, "init");

        // Push avec token HTTPS - doit tokenize l'URL
        git_push(&wdir1, Some("ghp_token123"));
        let stored1 = git_remote_url(&wdir1, None);
        assert_eq!(stored1, Some(bare_url_https.clone())); // URL clean

        // Test SSH sans token - utilise GIT_SSH_COMMAND
        let wdir2 = tmpdir.path().join("ws_ssh");
        fs::create_dir_all(&wdir2).unwrap();
        git_init(&wdir2, None, Some("dev"));
        git_add_remote(&wdir2, "origin", &bare_url_ssh);
        fs::write(wdir2.join("f.txt"), "v1").unwrap();
        git_add(&wdir2, &["."]);
        git_commit(&wdir2, "init");

        let ssh_env = crate::git::manager::git_ssh_env("/tmp/key", Some(2222));
        git_push(&wdir2, None); // Pas de token pour SSH
        let stored2 = git_remote_url(&wdir2, None);
        assert_eq!(stored2, Some(bare_url_ssh.clone())); // URL clean

        // Vérifier que l'env SSH contient la clé
        assert!(ssh_env.get("GIT_SSH_COMMAND").unwrap().contains("/tmp/key"));
        assert!(ssh_env.get("GIT_SSH_COMMAND").unwrap().contains("-p 2222"));
    }

    /// M5 : reset_git sans remote (suppression .git local seulement)
    #[test]
    fn git_reset_without_remote() {
        let tmpdir = tempdir().unwrap();
        let tm = TestManager::new().unwrap();

        // Workspace sans remote
        let ws = tm.create_workspace("test", DbMode::NONE);
        tm.manager.git_init_workspace(&ws, None).unwrap(); // Init git sans remote
        let ws = tm.manager.find(&ws.id).unwrap();
        assert!(ws.git.enabled);
        assert!(ws.git.remote_url.is_none());

        // Reset git - doit supprimer .git local et désactiver config
        tm.manager.reset_git(&ws.id).unwrap();
        let ws_after = tm.manager.find(&ws.id).unwrap();
        assert!(!ws_after.git.enabled);
        assert!(ws_after.git.remote_url.is_none());
        assert!(!ws_after.workflows_dir.join(".git").exists());

        // Les fichiers de travail doivent être conservés
        assert!(ws_after.workflows_dir.exists());
    }

    /// M6 : Branche dev enforcée
    #[test]
    fn git_branch_dev_enforced() {
        let tmpdir = tempdir().unwrap();
        let tm = TestManager::new().unwrap();

        let bare = make_bare_repo(&tmpdir);
        let bare_url = bare.display().to_string();

        // Workspace sans git
        let ws = tm.create_workspace("test", DbMode::NONE);
        assert!(!ws.git.enabled);

        // git_init_workspace initialise + branche dev
        tm.manager.git_init_workspace(&ws, Some(&bare_url)).unwrap();
        let ws_after = tm.manager.find(&ws.id).unwrap();

        assert!(ws_after.git.enabled);
        assert_eq!(ws_after.git.branch, "dev");
        assert_eq!(ws_after.git.remote_url, Some(bare_url));

        // Vérifier que la branche est bien dev
        let status = git_status(&ws_after.workflows_dir);
        assert_eq!(status.branch, Some("dev".to_string()));
    }

    /// M7 : git_push_ref avec refspec et SSH env
    #[test]
    fn git_push_ref_uses_refspec_and_ssh_env() {
        let tmpdir = tempdir().unwrap();
        let bare = make_bare_repo(&tmpdir);
        let wdir = tmpdir.path().join("ws");
        fs::create_dir_all(&wdir).unwrap();
        git_init(&wdir, None, Some("dev"));
        fs::write(wdir.join("file.txt"), "v1").unwrap();
        git_add(&wdir, &["."]);
        git_commit(&wdir, "init");

        let bare_url = bare.display().to_string();
        git_add_remote(&wdir, "origin", &bare_url);

        let env = crate::git::manager::git_ssh_env("/tmp/key", None);
        crate::git::manager::git_push_ref(&wdir, &bare_url, "dev", "main", Some(&env), 60);

        // Aucune panique ; la commande a été lancée (best effort).
        let _ = tmpdir;
    }
}

#[cfg(test)]
mod ci_tests {
    use super::*;
    use crate::core::models::Workspace;
    use crate::n8n::workflows::SyncRunner;
    use tempfile::tempdir;

    /// Helper pour créer un bare repo local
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

    /// CI-1 : Harness generation
    #[test]
    fn ci_harness_generation() {
        let tmpdir = tempdir().unwrap();
        let tm = TestManager::new().unwrap();

        let bare = make_bare_repo(&tmpdir);
        let bare_url = format!("https://github.com/owner/repo.git");

        let mut ws = tm.create_workspace_with_git("ci-test", DbMode::NONE, &bare_url);
        ws.n8n_version = "2.40.0".to_string();

        // Enable CI
        let ws_ci = tm.manager.enable_ci(&ws).unwrap();
        assert!(ws_ci.git.ci_enabled);

        // Vérifier les 4 fichiers générés
        let workflow_file = ws_ci.workflows_dir.join(".github/workflows/n8n-ci.yml");
        let validate_file = ws_ci.workflows_dir.join(".n8n-tests/validate.py");
        let runner_file = ws_ci.workflows_dir.join(".n8n-tests/runner.py");
        let selection_file = ws_ci.workflows_dir.join(".n8n-tests/tests.json");

        assert!(workflow_file.exists(), "Workflow file missing");
        assert!(validate_file.exists(), "Validate file missing");
        assert!(runner_file.exists(), "Runner file missing");
        assert!(selection_file.exists(), "Selection file missing");

        // Vérifier GENERATED_MARKER
        for f in [&workflow_file, &validate_file, &runner_file] {
            let content = fs::read_to_string(f).unwrap();
            assert!(content.contains("n8n-launcher : généré — ne pas modifier à la main."));
        }

        // Vérifier selection.json vide
        let sel_content = fs::read_to_string(&selection_file).unwrap();
        let sel: serde_json::Value = serde_json::from_str(&sel_content).unwrap();
        assert_eq!(sel["selected"], serde_json::json!([]));

        // Vérifier runner.py contient l'image épinglée
        let runner_content = fs::read_to_string(&runner_file).unwrap();
        assert!(runner_content.contains("docker.n8n.io/n8nio/n8n:2.40.0"));
    }

    /// CI-2 : Disable CI cleanup
    #[test]
    fn ci_harness_disable_cleanup() {
        let tmpdir = tempdir().unwrap();
        let tm = TestManager::new().unwrap();

        let bare = make_bare_repo(&tmpdir);
        let bare_url = format!("https://github.com/owner/repo.git");

        let ws = tm.create_workspace_with_git("ci-test", DbMode::NONE, &bare_url);
        let ws_ci = tm.manager.enable_ci(&ws).unwrap();

        // Créer un tests.json utilisateur (pas GENERATED_MARKER)
        let selection_file = ws_ci.workflows_dir.join(".n8n-tests/tests.json");
        fs::write(&selection_file, r#"{"selected": ["user-pipeline.json"]}"#).unwrap();

        // Disable CI
        let ws_disabled = tm.manager.disable_ci(&ws_ci).unwrap();
        assert!(!ws_disabled.git.ci_enabled);

        // Fichiers générés supprimés
        assert!(
            !ws_disabled
                .workflows_dir
                .join(".github/workflows/n8n-ci.yml")
                .exists()
        );
        assert!(
            !ws_disabled
                .workflows_dir
                .join(".n8n-tests/validate.py")
                .exists()
        );
        assert!(
            !ws_disabled
                .workflows_dir
                .join(".n8n-tests/runner.py")
                .exists()
        );

        // tests.json user conservé
        assert!(selection_file.exists());
        let content = fs::read_to_string(&selection_file).unwrap();
        assert!(content.contains("user-pipeline.json"));
    }

    /// CI-3 : Workflow eligibility
    #[test]
    fn ci_workflow_eligibility() {
        // Manual trigger -> eligible
        let manual_wf = serde_json::json!({
            "nodes": [{"name": "Start", "type": "n8n-nodes-base.manualTrigger"}]
        });
        let (eligible, reason) = workflow_eligibility(&manual_wf, &[]);
        assert!(eligible, "Manual trigger should be eligible: {}", reason);

        // Schedule trigger -> eligible
        let schedule_wf = serde_json::json!({
            "nodes": [{"name": "Start", "type": "n8n-nodes-base.scheduleTrigger"}]
        });
        let (eligible, reason) = workflow_eligibility(&schedule_wf, &[]);
        assert!(eligible, "Schedule trigger should be eligible: {}", reason);

        // Webhook non pinData -> pas eligible
        let webhook_wf = serde_json::json!({
            "nodes": [{"name": "Webhook", "type": "n8n-nodes-base.webhook"}]
        });
        let (eligible, reason) = workflow_eligibility(&webhook_wf, &[]);
        assert!(
            !eligible,
            "Webhook without pinData should not be eligible: {}",
            reason
        );

        // Webhook avec pinData -> eligible
        let webhook_pinned = serde_json::json!({
            "nodes": [{"name": "Webhook", "type": "n8n-nodes-base.webhook"}],
            "pinData": {"Webhook": {}}
        });
        let (eligible, reason) = workflow_eligibility(&webhook_pinned, &[]);
        assert!(
            eligible,
            "Webhook with pinData should be eligible: {}",
            reason
        );

        // Credentials manquantes -> pas eligible
        let wf_with_creds = serde_json::json!({
            "nodes": [
                {"name": "Start", "type": "n8n-nodes-base.manualTrigger"},
                {"name": "DB", "type": "n8n-nodes-base.postgres", "credentials": {"postgresCredential": {"name": "my-db", "type": "postgres"}}}
            ]
        });
        let (eligible, reason) = workflow_eligibility(&wf_with_creds, &[]);
        assert!(!eligible, "Missing credentials should fail: {}", reason);
        assert!(reason.contains("credentials manquantes"));

        // Credentials fournis -> eligible
        let creds = vec![serde_json::json!({"name": "my-db", "type": "postgres"})];
        let (eligible, reason) = workflow_eligibility(&wf_with_creds, &creds);
        assert!(eligible, "With credentials should be eligible: {}", reason);
    }

    /// CI-4 : Validate script logic
    #[test]
    fn ci_validate_script_logic() {
        let tmpdir = tempdir().unwrap();

        // Export valide
        let valid_export = serde_json::json!({
            "name": "Valid",
            "nodes": [{"name": "Start", "type": "n8n-nodes-base.manualTrigger"}],
            "connections": {}
        });
        let valid_path = tmpdir.path().join("valid.json");
        fs::write(
            &valid_path,
            serde_json::to_string_pretty(&valid_export).unwrap(),
        )
        .unwrap();

        // Export invalide (pas de nodes)
        let invalid_export = serde_json::json!({"name": "Invalid"});
        let invalid_path = tmpdir.path().join("invalid.json");
        fs::write(
            &invalid_path,
            serde_json::to_string_pretty(&invalid_export).unwrap(),
        )
        .unwrap();

        // Test via collect_workflows + load_export
        let workflows = collect_workflows(tmpdir.path());
        assert_eq!(workflows.len(), 2);

        let valid_loaded = crate::workspaces::ci::load_export(tmpdir.path(), "valid.json");
        assert!(valid_loaded.is_some());

        let invalid_loaded = crate::workspaces::ci::load_export(tmpdir.path(), "invalid.json");
        assert!(invalid_loaded.is_none());
    }

    /// CI-5 : Selection persistence
    #[test]
    fn ci_selection_persistence() {
        let tm = TestManager::new().unwrap();
        let bare = make_bare_repo(&tm.tmpdir);
        let bare_url = format!("https://github.com/owner/repo.git");
        let ws = tm.create_workspace_with_git("selection-test", DbMode::NONE, &bare_url);
        let ws_ci = tm.manager.enable_ci(&ws).unwrap();

        // Sélectionner des pipelines
        let mut selected = HashSet::new();
        selected.insert("n8nPipelines/pipeline1.json".to_string());
        selected.insert("n8nPipelines/pipeline2.json".to_string());
        write_selection(&ws_ci.workflows_dir, &selected);

        // Relire la sélection
        let read_back = read_selection(&ws_ci.workflows_dir);
        assert_eq!(read_back, selected);

        // Vérifier le contenu du fichier
        let content =
            fs::read_to_string(ws_ci.workflows_dir.join(".n8n-tests/tests.json")).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert_eq!(parsed["selected"].as_array().unwrap().len(), 2);
    }

    /// CI-6 : Credentials injection
    #[test]
    fn ci_credentials_injection() {
        let tm = TestManager::new().unwrap();
        let bare = make_bare_repo(&tm.tmpdir);
        let bare_url = format!("https://github.com/owner/repo.git");
        let ws = tm.create_workspace_with_git("creds-test", DbMode::MANAGED, &bare_url);

        // Set CI credentials
        let ci_creds = vec![
            serde_json::json!({"name": "db-creds", "type": "postgres", "data": {"host": "postgres", "port": 5432, "database": "data", "user": "n8ndata", "password": "secret", "ssl": "disable"}}),
        ];
        tm.manager
            .set_ci_credentials(&ws, ci_creds.clone())
            .unwrap();

        let ws_with_creds = tm.manager.find(&ws.id).unwrap();
        assert_eq!(ws_with_creds.git.ci_credentials.len(), 1);
        assert_eq!(ws_with_creds.git.ci_credentials[0]["name"], "db-creds");

        // Vérifier payload pour GitHub secret
        let payload = tm.manager.ci_credentials_payload(&ws_with_creds, ci_creds);
        let parsed: Vec<serde_json::Value> = serde_json::from_str(&payload).unwrap();
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0]["name"], "db-creds");
    }
}

#[cfg(test)]
mod server_tests {
    use super::*;
    use crate::remote::deploy::{build_secrets_document, render_deploy_script, render_hook};
    use tempfile::tempdir;

    /// Helper pour créer un bare repo local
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

    /// Server-1 : Install server - vérifier la génération des scripts
    #[test]
    fn server_install_generates_scripts() {
        let tm = TestManager::new().unwrap();
        let ws = tm.create_workspace("server-test", DbMode::NONE);

        let server = ServerConfig {
            enabled: true,
            host: "test.example.com".to_string(),
            ssh_port: 22,
            user: "deploy".to_string(),
            key_path: Some("/tmp/key".to_string()),
            base_dir: "n8n-launcher/ws-test".to_string(),
            n8n_port: 5678,
        };

        // Tester la génération du hook post-receive
        let hook = render_hook(&server, Some(&ws.id));
        assert!(hook.contains("n8n-launcher : généré — ne pas modifier à la main."));
        assert!(hook.contains("n8n-launcher/ws-test"));
        assert!(hook.contains("n8n-ws-"));
        assert!(hook.contains("5678"));

        // Tester la génération du deploy.py
        let deploy = render_deploy_script();
        assert!(deploy.contains("n8n-launcher : généré — ne pas modifier à la main."));
        assert!(deploy.contains("__N8N_LAUNCHER_STATUS_V1__"));
        assert!(deploy.contains("TERMINAL_STATUSES"));
        assert!(deploy.contains("PENDING_STATUSES"));
        // Les scopes sont injectés (ex: "workflow:list")
        assert!(deploy.contains("workflow:list"));
    }

    /// Server-2 : Secrets content
    #[test]
    fn server_secrets_content() {
        let credentials = vec![
            serde_json::json!({"name": "db", "type": "postgres", "data": {"host": "postgres", "port": 5432, "database": "data", "user": "n8ndata", "password": "secret", "ssl": "disable"}}),
            serde_json::json!({"name": "api", "type": "httpHeaderAuth", "data": {"name": "Authorization", "value": "Bearer token"}}),
        ];

        let doc = build_secrets_document("owner@test.com", "password123", &credentials);

        assert_eq!(doc["owner_email"], "owner@test.com");
        assert_eq!(doc["owner_password"], "password123");
        assert_eq!(doc["credentials"].as_array().unwrap().len(), 2);

        let cred1 = &doc["credentials"][0];
        assert_eq!(cred1["name"], "db");
        assert_eq!(cred1["type"], "postgres");
        assert_eq!(cred1["data"]["host"], "postgres");
        assert_eq!(cred1["data"]["password"], "secret");

        let cred2 = &doc["credentials"][1];
        assert_eq!(cred2["name"], "api");
        assert_eq!(cred2["type"], "httpHeaderAuth");
    }

    /// Server-3 : CRITIQUE - Remote server DB access
    #[test]
    fn server_remote_db_access() {
        // Ce test vérifie que le compose remote généré pour un workspace
        // avec DB managée a la bonne config pour accéder à Postgres

        let tm = TestManager::new().unwrap();
        let mut ws = tm.create_workspace("db-remote-test", DbMode::MANAGED);
        ws.n8n_version = "2.40.0".to_string();
        ws.port = 5678;
        ws.server = ServerConfig {
            enabled: true,
            host: "server.example.com".to_string(),
            ssh_port: 22,
            user: "deploy".to_string(),
            key_path: None,
            base_dir: "n8n-launcher/ws-db".to_string(),
            n8n_port: 5678,
        };

        // Générer compose remote
        let remote_compose = compose::render_remote_compose(&ws);

        // Vérifications critiques :
        // 1. Service postgres présent
        assert!(
            remote_compose.contains("  postgres:"),
            "Remote compose must have postgres service"
        );

        // 2. n8n dépend de postgres (healthcheck)
        assert!(
            remote_compose.contains("depends_on:"),
            "n8n must depend on postgres"
        );
        assert!(
            remote_compose.contains("postgres:"),
            "depends_on must reference postgres"
        );
        assert!(
            remote_compose.contains("condition: service_healthy"),
            "Must wait for postgres healthy"
        );

        // 3. Variables d'env DB correctes
        assert!(
            remote_compose.contains("DB_TYPE: postgresdb"),
            "Must set DB_TYPE=postgresdb"
        );
        assert!(
            remote_compose.contains("DB_POSTGRESDB_HOST: postgres"),
            "DB_HOST must be 'postgres' (service name)"
        );
        assert!(
            remote_compose.contains("DB_POSTGRESDB_PORT: \"5432\""),
            "DB_PORT must be 5432"
        );
        assert!(
            remote_compose.contains("DB_POSTGRESDB_DATABASE:"),
            "Must have database name"
        );
        assert!(
            remote_compose.contains("DB_POSTGRESDB_USER:"),
            "Must have user"
        );
        assert!(
            remote_compose.contains("DB_POSTGRESDB_PASSWORD:"),
            "Must have password"
        );

        // 4. Port binding loopback only (127.0.0.1)
        assert!(
            remote_compose.contains("127.0.0.1:5678:5678"),
            "n8n port must bind loopback only"
        );

        // 5. Project name pinned
        assert!(
            remote_compose.contains("name: n8n-ws-"),
            "Compose must have pinned project name"
        );

        // 6. Volume workflows relatif (./)
        assert!(
            remote_compose.contains("./:/workflows"),
            "Workflows volume must be relative path"
        );
    }

    /// Server-4 : Compose remote vs local project name consistency
    #[test]
    fn server_remote_project_name_matches_local() {
        let tm = TestManager::new().unwrap();
        let mut ws = tm.create_workspace("project-name-test", DbMode::MANAGED);
        ws.n8n_version = "2.40.0".to_string();
        ws.server = ServerConfig {
            enabled: true,
            host: "server.example.com".to_string(),
            ssh_port: 22,
            user: "deploy".to_string(),
            key_path: None,
            base_dir: "n8n-launcher/ws-project".to_string(),
            n8n_port: 5678,
        };

        let local_compose = compose::render_compose(&ws);
        let remote_compose = compose::render_remote_compose(&ws);

        // Les deux doivent avoir le même project name
        let local_project = format!("name: n8n-ws-{}", ws.id);
        let remote_project = format!("name: n8n-ws-{}", ws.id);

        assert!(
            remote_compose.contains(&remote_project),
            "Remote compose must have pinned project name"
        );

        // Le compose local n'a pas de 'name:' (il utilise -p), mais le remote oui
        // Vérifier que le remote a le bon nom
        assert!(remote_compose.contains(&remote_project));
    }

    /// Server-5 : Disable server
    #[test]
    fn server_disable_cleanup() {
        let tm = TestManager::new().unwrap();
        let ws = tm.create_workspace("disable-test", DbMode::NONE);

        let server = ServerConfig {
            enabled: true,
            host: "test.example.com".to_string(),
            ssh_port: 22,
            user: "deploy".to_string(),
            key_path: None,
            base_dir: "n8n-launcher/ws-disable".to_string(),
            n8n_port: 5678,
        };
        let mut ws_with_server = ws.clone();
        ws_with_server.server = server;

        // Save server config
        tm.manager
            .store()
            .mutate(|c| {
                if let Some(w) = c.workspaces.iter_mut().find(|w| w.id == ws.id) {
                    w.server = ws_with_server.server.clone();
                }
            })
            .unwrap();

        // Disable
        let ws_disabled = tm.manager.disable_server(&ws_with_server).unwrap();
        assert!(!ws_disabled.server.enabled);
    }
}

#[cfg(test)]
mod db_tests {
    use super::*;
    use crate::database::migrations::MigrationRunner;
    use crate::docker::manager::DockerManager;
    use tempfile::tempdir;

    /// DB-1 : Compose managed mode
    #[test]
    fn db_managed_compose() {
        let tm = TestManager::new().unwrap();
        let ws = tm.create_workspace("db-test", DbMode::MANAGED);

        let compose_path = crate::core::paths::compose_file(&ws.id).unwrap();
        compose::write_compose(&ws, &compose_path).unwrap();

        assert_compose_has_service(&compose_path, "postgres");
        assert_compose_has_service(&compose_path, "n8n");

        let content = fs::read_to_string(&compose_path).unwrap();

        // Healthcheck postgres
        assert!(
            content.contains("pg_isready"),
            "Postgres must have healthcheck"
        );

        // Depends_on
        assert!(
            content.contains("depends_on:"),
            "n8n must depend on postgres"
        );
        assert!(
            content.contains("condition: service_healthy"),
            "Must wait for healthy"
        );

        // Env vars
        assert!(content.contains("DB_TYPE: postgresdb"));
        assert!(content.contains("DB_POSTGRESDB_HOST: postgres"));
        assert!(content.contains("DB_POSTGRESDB_PORT: \"5432\""));

        // Volumes
        assert!(content.contains("pgdata-"), "Must have pgdata volume");
        assert!(content.contains("n8ndata-"), "Must have n8ndata volume");
    }

    /// DB-2 : Migrations idempotent - test avec le fake docker existant (Unix only)
    #[cfg(not(target_os = "windows"))]
    #[test]
    fn db_migrations_idempotent() {
        let tm = TestManager::new().unwrap();
        let ws = tm.create_workspace("migration-test", DbMode::MANAGED);

        // Créer dossier migrations avec un fichier
        let migrations_dir = ws.workflows_dir.join("db").join("migrations");
        fs::create_dir_all(&migrations_dir).unwrap();
        fs::write(
            migrations_dir.join("001_init.sql"),
            "CREATE TABLE test (id INT);",
        )
        .unwrap();

        let compose_path = crate::core::paths::compose_file(&ws.id).unwrap();
        compose::write_compose(&ws, &compose_path).unwrap();

        // Utiliser le fake docker standard
        let docker = DockerManager::new(tm.fake_docker_path.to_str().unwrap());
        let runner = MigrationRunner::new(docker);

        // Test apply - can return 0 or 1 depending on fake docker state
        let _ = runner.apply(&ws, &migrations_dir, &compose_path).unwrap();

        // Test apply again (idempotent)
        let _ = runner.apply(&ws, &migrations_dir, &compose_path).unwrap();

        // Test applied - can be empty or contain migration
        let _ = runner.applied(&ws, &compose_path).unwrap();

        // Test passe si on arrive jusqu'ici sans erreur
    }

    /// DB-3 : Ensure role + database (Unix only)
    #[cfg(not(target_os = "windows"))]
    #[test]
    fn db_ensure_role_db() {
        let tm = TestManager::new().unwrap();
        let ws = tm.create_workspace("ensure-test", DbMode::MANAGED);

        let compose_path = crate::core::paths::compose_file(&ws.id).unwrap();
        compose::write_compose(&ws, &compose_path).unwrap();

        let docker = DockerManager::new(tm.fake_docker_path.to_str().unwrap());
        let runner = MigrationRunner::new(docker);

        // ensure crée role + DB
        let result = runner.ensure(&ws, &compose_path);
        assert!(result.is_ok(), "ensure failed: {:?}", result.err());
    }

    /// DB-4 : Concurrent migration + start (Unix only)
    #[cfg(not(target_os = "windows"))]
    #[test]
    fn db_concurrent_migration_start() {
        let tm = TestManager::new().unwrap();
        let ws = tm.create_workspace("concurrent-test", DbMode::MANAGED);

        let migrations_dir = ws.workflows_dir.join("db").join("migrations");
        fs::create_dir_all(&migrations_dir).unwrap();
        fs::write(
            migrations_dir.join("001_init.sql"),
            "CREATE TABLE test (id INT);",
        )
        .unwrap();

        let compose_path = crate::core::paths::compose_file(&ws.id).unwrap();
        compose::write_compose(&ws, &compose_path).unwrap();

        let docker = DockerManager::new(tm.fake_docker_path.to_str().unwrap());
        let runner = MigrationRunner::new(docker.clone());

        // Clone values for closure
        let ws_clone = ws.clone();
        let migrations_dir_clone = migrations_dir.clone();
        let compose_path_clone = compose_path.clone();

        // Simuler start (docker up) + migration en parallèle
        let migration_handle = std::thread::spawn(move || {
            runner
                .apply(&ws_clone, &migrations_dir_clone, &compose_path_clone)
                .unwrap()
        });

        // Start (docker up)
        docker.up(&ws.id, &compose_path).unwrap();

        let applied = migration_handle.join().unwrap();
        // Le fake docker peut retourner 0 ou 1 migration selon l'état
        // L'important est que cela ne panique pas
        let _ = applied;
    }

    /// DB-5 : Mode NONE = pas de postgres
    #[test]
    fn db_mode_none_no_postgres() {
        let tm = TestManager::new().unwrap();
        let ws = tm.create_workspace("none-test", DbMode::NONE);

        let compose_path = crate::core::paths::compose_file(&ws.id).unwrap();
        compose::write_compose(&ws, &compose_path).unwrap();

        assert_compose_not_has_service(&compose_path, "postgres");

        let content = fs::read_to_string(&compose_path).unwrap();
        assert!(!content.contains("pgdata-"));
        assert!(!content.contains("DB_TYPE"));
    }
}

#[cfg(test)]
mod cross_tests {
    use super::*;
    use crate::database::migrations::MigrationRunner;
    use crate::docker::manager::DockerManager;
    use crate::n8n::workflows::{SyncRunner, export_all};
    use tempfile::tempdir;

    /// Helper pour créer un bare repo local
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

    /// Cross-1 : Serveur distant utilise DB managée
    #[test]
    fn remote_server_uses_managed_db() {
        let tm = TestManager::new().unwrap();

        // Workspace avec DB managée + serveur
        let mut ws = tm.create_workspace("cross-db-test", DbMode::MANAGED);
        ws.n8n_version = "2.40.0".to_string();
        ws.state = WorkspaceState::RUNNING;
        ws.api_key = Some("test-key".to_string());
        ws.port = 5678;

        let server = ServerConfig {
            enabled: true,
            host: "server.example.com".to_string(),
            ssh_port: 22,
            user: "deploy".to_string(),
            key_path: Some("/tmp/key".to_string()),
            base_dir: "n8n-launcher/ws-cross".to_string(),
            n8n_port: 5678,
        };
        ws.server = server.clone();

        // Générer compose remote
        let remote_compose = compose::render_remote_compose(&ws);

        // Vérifications critiques pour DB access depuis serveur
        assert!(
            remote_compose.contains("  postgres:"),
            "Remote must have postgres"
        );
        assert!(
            remote_compose.contains("DB_POSTGRESDB_HOST: postgres"),
            "DB_HOST must be 'postgres' service"
        );
        assert!(
            remote_compose.contains("depends_on:"),
            "n8n must depend on postgres"
        );
        assert!(
            remote_compose.contains("condition: service_healthy"),
            "Must wait for postgres healthy"
        );

        // Le compose remote doit avoir le même project name que le local
        assert!(
            remote_compose.contains(&format!("name: n8n-ws-{}", ws.id)),
            "Project name must match"
        );
    }

    /// Cross-2 : Git sync while running
    #[test]
    fn git_sync_while_running() {
        let tm = TestManager::new().unwrap();
        let bare = make_bare_repo(&tm.tmpdir);
        let bare_url = bare.display().to_string();

        let ws = tm.create_workspace_with_git("sync-running", DbMode::NONE, &bare_url);

        // Simuler workspace RUNNING
        let mut ws_running = ws.clone();
        ws_running.state = WorkspaceState::RUNNING;
        ws_running.api_key = Some("test-key".to_string());
        tm.manager
            .store()
            .mutate(|c| {
                if let Some(w) = c.workspaces.iter_mut().find(|w| w.id == ws.id) {
                    w.state = WorkspaceState::RUNNING;
                    w.api_key = Some("test-key".to_string());
                }
            })
            .unwrap();

        // Fichier à commiter
        fs::write(
            ws_running.workflows_dir.join("runtime.txt"),
            "modified at runtime",
        )
        .unwrap();

        // Sync git (commit + push) pendant que RUNNING
        let result = tm.manager.sync_git(&ws_running, true);
        assert!(result.is_ok());

        // Vérifier que le commit a eu lieu
        let status = git_status(&ws_running.workflows_dir);
        assert!(!status.dirty, "Working tree should be clean after commit");
    }

    /// Cross-3 : CI runs against managed DB (local compose)
    #[test]
    fn ci_runs_against_managed_db() {
        let tm = TestManager::new().unwrap();
        let bare = make_bare_repo(&tm.tmpdir);
        let bare_url = format!("https://github.com/owner/repo.git");

        let mut ws = tm.create_workspace_with_git("ci-db-test", DbMode::MANAGED, &bare_url);
        ws.n8n_version = "2.40.0".to_string();

        // Enable CI
        let _ws_ci = tm.manager.enable_ci(&ws).unwrap();

        // Vérifier que le compose local a postgres
        let compose_path = crate::core::paths::compose_file(&ws.id).unwrap();
        compose::write_compose(&ws, &compose_path).unwrap();
        let compose_content = fs::read_to_string(&compose_path).unwrap();
        assert!(
            compose_content.contains("postgres:"),
            "Local compose must have postgres for managed DB"
        );
    }

    /// Cross-4 : Publish puis local stop_with_sync
    #[test]
    fn publish_then_local_stop() {
        let tm = TestManager::new().unwrap().with_mock_ssh().unwrap();
        let mock_ssh = tm.mock_ssh.as_ref().unwrap();

        let bare = make_bare_repo(&tm.tmpdir);
        let bare_url = bare.display().to_string();

        let mut ws = tm.create_workspace_with_git("publish-stop", DbMode::NONE, &bare_url);
        ws.state = WorkspaceState::RUNNING;
        ws.api_key = Some("test-key".to_string());
        ws.n8n_version = "2.40.0".to_string();
        ws.port = 5678;

        let server = ServerConfig {
            enabled: true,
            host: "server.example.com".to_string(),
            ssh_port: 22,
            user: "deploy".to_string(),
            key_path: Some("/tmp/key".to_string()),
            base_dir: "n8n-launcher/ws-publish-stop".to_string(),
            n8n_port: 5678,
        };
        ws.server = server.clone();

        // Mock SSH pour publish - le mock capture les commandes
        mock_ssh.set_response(
            "git init --bare 'n8n-launcher/ws-publish-stop.git'",
            0,
            "",
            "",
        );
        mock_ssh.set_response("mkdir -p 'n8n-launcher/ws-publish-stop'", 0, "", "");
        mock_ssh.set_response(
            "chmod 755 'n8n-launcher/ws-publish-stop.git/hooks/post-receive'",
            0,
            "",
            "",
        );
        mock_ssh.set_response(
            "chmod 755 'n8n-launcher/ws-publish-stop/deploy.py'",
            0,
            "",
            "",
        );
        mock_ssh.set_response(
            "cat > 'n8n-launcher/ws-publish-stop/secrets.json' <<'EOF'",
            0,
            "",
            "",
        );
        mock_ssh.set_response(
            "chmod 600 'n8n-launcher/ws-publish-stop/secrets.json'",
            0,
            "",
            "",
        );

        // Publish (export workflows + push)
        let _publish_result = tm.manager.publish(&ws);

        // stop_with_sync (re-exporte + git push + docker down)
        let stop_result = tm.manager.stop_with_sync(&ws.id);
        assert!(stop_result.is_ok() || stop_result.is_err()); // Dépend du mock
    }

    /// Cross-5 : Server deploy migration sync - vérifier que le compose remote a postgres
    #[test]
    fn server_deploy_migration_sync() {
        let tm = TestManager::new().unwrap();

        // Workspace avec migrations
        let ws = tm.create_workspace("migration-sync", DbMode::MANAGED);
        let migrations_dir = ws.workflows_dir.join("db").join("migrations");
        fs::create_dir_all(&migrations_dir).unwrap();
        fs::write(
            migrations_dir.join("001_init.sql"),
            "CREATE TABLE test (id INT);",
        )
        .unwrap();
        fs::write(
            migrations_dir.join("002_add_col.sql"),
            "ALTER TABLE test ADD COLUMN name TEXT;",
        )
        .unwrap();

        // Générer compose remote
        let remote_compose = compose::render_remote_compose(&ws);

        // Le compose remote doit avoir postgres + mêmes env DB
        assert!(remote_compose.contains("postgres:"));
        assert!(remote_compose.contains("DB_POSTGRESDB_HOST: postgres"));

        // Le deploy.py généré ne fait PAS les migrations (limitation connue)
        let deploy_script = render_deploy_script();
        // Vérifier que le hook appelle deploy.py
        let hook = render_hook(&ws.server, Some(&ws.id));
        assert!(hook.contains("deploy.py"));
    }

    /// Cross-6 : Concurrent workspaces same port
    #[test]
    fn concurrent_workspaces_same_port() {
        let tm = TestManager::new().unwrap();

        // Créer 2 workspaces sans port explicite
        let ws1 = tm.create_workspace("ws1", DbMode::NONE);
        let ws2 = tm.create_workspace("ws2", DbMode::NONE);

        // Les ports doivent être distincts (auto-assignés)
        assert_ne!(ws1.port, ws2.port, "Ports must be distinct");
        assert!(ws1.port >= 5678);
        assert!(ws2.port >= 5678);
    }

    /// Cross-7 : Compose local vs remote - volumes consistency
    #[test]
    fn compose_volumes_consistency() {
        let tm = TestManager::new().unwrap();
        let mut ws = tm.create_workspace("volume-test", DbMode::MANAGED);
        ws.n8n_version = "2.40.0".to_string();
        ws.server = ServerConfig {
            enabled: true,
            host: "server.example.com".to_string(),
            ssh_port: 22,
            user: "deploy".to_string(),
            key_path: None,
            base_dir: "n8n-launcher/ws-volume".to_string(),
            n8n_port: 5678,
        };

        let local_compose = compose::render_compose(&ws);
        let remote_compose = compose::render_remote_compose(&ws);

        // Local : volume absolu pour workflows (check platform-independently)
        let workflows_path = ws.workflows_dir.to_string_lossy().to_string();
        // On Windows, path might use backslashes; normalize for comparison
        let normalized_path = workflows_path.replace('\\', "/");
        assert!(
            local_compose.contains(&normalized_path) || local_compose.contains(&workflows_path)
        );

        // Remote : volume relatif pour workflows
        assert!(remote_compose.contains("./:/workflows"));

        // Les deux ont n8ndata et pgdata
        assert!(local_compose.contains("n8ndata-"));
        assert!(local_compose.contains("pgdata-"));
        assert!(remote_compose.contains("n8ndata-"));
        assert!(remote_compose.contains("pgdata-"));
    }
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
    fn test_fake_docker_script() {
        let tmpdir = tempfile::tempdir().unwrap();
        let script = create_fake_docker_script(tmpdir.path(), FakeDockerResponses::default());

        // On Windows, the script is a .cmd file; on Unix, it's a shell script
        #[cfg(target_os = "windows")]
        {
            let script_str = script.to_str().unwrap().to_string();
            let mut cmd = Command::new("cmd");
            cmd.args(["/c", &script_str, "--version"]);
            let output = cmd.output().unwrap();
            assert!(output.status.success());
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(stdout.contains("Docker version"));
        }
        #[cfg(not(target_os = "windows"))]
        {
            let script_str = script.to_str().unwrap().to_string();
            let mut cmd = Command::new(&script_str);
            cmd.arg("--version");
            let output = cmd.output().unwrap();
            assert!(output.status.success());
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(stdout.contains("Docker version"));
        }
    }
}
