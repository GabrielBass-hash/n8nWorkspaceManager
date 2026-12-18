//! Dev only: prépare la config du banc d'essai visuel (`scripts/dev-visual.sh`).
//!
//! Écrit `AppConfig` + N workspaces STOPPED dans la config isolée désignée par
//! `XDG_CONFIG_HOME` / `XDG_DATA_HOME`, et dans un dossier de travail imposé par
//! `N8N_LAUNCHER_VISUAL_WORK_DIR`. Aucun effet sur la config réelle : le script
//! appelant isole les `XDG_*` et refuse de tourner sans ces variables.
//!
//! Ce seed initialise aussi :
//!   - Un dépôt bare local (simule GitHub) dans $SANDBOX/git-remote
//!   - Git initialisé dans chaque workspace (branche dev, remote = bare repo)
//!   - Exports de workflows d'exemple dans n8nPipelines/
//!   - Harness CI (.github/workflows/n8n-ci.yml, .n8n-tests/*, tests.json)
//!   - Token GitHub factice dans la config (pour l'UI)
//!
//! Usage : `cargo run --example seed_dev_config -- [N]`

use std::collections::HashSet;
use std::path::PathBuf;

use n8n_launcher::core::config::ConfigStore;
use n8n_launcher::core::models::{
    AppConfig, DbConfig, DbMode, GitConfig, Workspace, WorkspaceState,
};
use n8n_launcher::core::paths;
use n8n_launcher::git::manager::{git_add, git_commit, git_init, git_push};
use n8n_launcher::workspaces::ci::{render_harness, write_selection};

/// Port du premier workspace de démonstration.
const FIRST_PORT: u16 = 5678;

/// Exports de workflows n8n d'exemple (JSON valides minimaux).
const SAMPLE_WORKFLOWS: &[(&str, &str)] = &[
    (
        "webhook-to-http.json",
        r#"{
  "name": "Webhook vers HTTP Request",
  "nodes": [
    {"name": "Webhook", "type": "n8n-nodes-base.webhook", "position": [250, 300], "parameters": {}, "typeVersion": 1},
    {"name": "HTTP Request", "type": "n8n-nodes-base.httpRequest", "position": [450, 300], "parameters": {"url": "https://api.example.com", "method": "POST"}, "typeVersion": 2}
  ],
  "connections": {"Webhook": {"main": [[{"node": "HTTP Request"}]]}},
  "settings": {}
}"#,
    ),
    (
        "schedule-to-email.json",
        r#"{
  "name": "Schedule vers Email",
  "nodes": [
    {"name": "Cron", "type": "n8n-nodes-base.scheduleTrigger", "position": [250, 300], "parameters": {"rule": {"interval": [{"field": "hours"}]}}, "typeVersion": 1},
    {"name": "Send Email", "type": "n8n-nodes-base.sendEmail", "position": [450, 300], "parameters": {"fromEmail": "test@example.com", "toEmail": "dest@example.com", "subject": "Test", "text": "Hello"}, "typeVersion": 1}
  ],
  "connections": {"Cron": {"main": [[{"node": "Send Email"}]]}},
  "settings": {}
}"#,
    ),
    (
        "manual-transform.json",
        r#"{
  "name": "Manuel vers Transform",
  "nodes": [
    {"name": "Start", "type": "n8n-nodes-base.manualTrigger", "position": [250, 300], "parameters": {}, "typeVersion": 1},
    {"name": "Set", "type": "n8n-nodes-base.set", "position": [450, 300], "parameters": {"values": {"string": [{"name": "message", "value": "Hello from n8n-launcher!"}]}}, "typeVersion": 2}
  ],
  "connections": {"Start": {"main": [[{"node": "Set"}]]}},
  "settings": {}
}"#,
    ),
];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count: usize = std::env::args()
        .nth(1)
        .map(|raw| raw.parse())
        .transpose()?
        .unwrap_or(2);

    // Garde-fous : jamais la config ni un dossier de travail réels.
    let work_dir = std::env::var("N8N_LAUNCHER_VISUAL_WORK_DIR")
        .map_err(|_| "N8N_LAUNCHER_VISUAL_WORK_DIR est requis (bac à sable)")?;
    let sandbox =
        std::env::var("XDG_CONFIG_HOME").map_err(|_| "XDG_CONFIG_HOME est requis (bac à sable)")?;
    if !work_dir.contains("n8n-launcher-visual") && !work_dir.starts_with(&sandbox) {
        return Err(format!("dossier de travail hors bac à sable : {work_dir}").into());
    }

    let db: PathBuf = paths::launcher_db()?;
    if let Some(parent) = db.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let store = ConfigStore::new(db.clone());

    // --- 1. Créer un dépôt bare local pour simuler GitHub ---
    let bare_repo = PathBuf::from(&sandbox).join("git-remote");
    std::fs::create_dir_all(&bare_repo)?;
    std::process::Command::new("git")
        .args(["init", "--bare", "--quiet"])
        .current_dir(&bare_repo)
        .output()
        .map_err(|e| format!("git init --bare failed: {e}"))?;

    let mut config = AppConfig::new(
        "dev@example.com".to_string(),
        "Password123".to_string(),
        PathBuf::from(&work_dir),
    );

    // Token GitHub factice pour l'UI (le vrai token n'est pas requis en local)
    config.github_token = Some("ghp_devtoken1234567890abcdef".to_string());

    for index in 0..count {
        let id = format!("dev-{}", index + 1);
        let workflows_dir = PathBuf::from(&work_dir).join(&id);
        let pipelines_dir = workflows_dir.join("n8nPipelines");
        std::fs::create_dir_all(&pipelines_dir)?;

        // --- 2. Écrire des exports de workflows d'exemple ---
        for (name, content) in SAMPLE_WORKFLOWS {
            std::fs::write(pipelines_dir.join(name), content)?;
        }

        // --- 3. Initialiser Git avec le bare repo comme remote ---
        let remote_url = format!("{}", bare_repo.display());
        git_init(&workflows_dir, Some(&remote_url), Some("dev"));
        n8n_launcher::git::manager::ensure_local_excludes(&workflows_dir);

        // --- 4. Commit initial + push vers le bare repo ---
        git_add(&workflows_dir, &[]);
        git_commit(&workflows_dir, "n8n-launcher: initial");
        // Push sans token (bare repo local = pas d'auth nécessaire)
        let _ = git_push(&workflows_dir, None);

        // --- 5. Générer le harness CI ---
        let harness_files = render_harness("2.40.0");
        for (rel, content) in harness_files {
            let target = workflows_dir.join(&rel);
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&target, content)?;
        }

        // --- 6. Sélection CI par défaut : toutes les pipelines cochées ---
        let mut selected = HashSet::new();
        for (name, _) in SAMPLE_WORKFLOWS {
            selected.insert(format!("n8nPipelines/{}", name));
        }
        write_selection(&workflows_dir, &selected);

        // --- 7. Commit + push du harness CI ---
        git_add(&workflows_dir, &[]);
        git_commit(
            &workflows_dir,
            "n8n-launcher: activer les tests GitHub Actions",
        );
        let _ = git_push(&workflows_dir, None);

        // --- 8. Créer le workspace avec git.enabled = true ---
        let mut ws = Workspace::new(
            id.clone(),
            format!("Workspace démo {}", index + 1),
            workflows_dir,
            FIRST_PORT + index as u16,
            DbConfig::new(DbMode::NONE),
        );
        ws.git = GitConfig {
            enabled: true,
            remote_url: Some(remote_url.clone()),
            branch: "dev".to_string(),
            ci_enabled: true,
            ci_credentials: vec![],
        };
        ws.state = WorkspaceState::STOPPED;
        config.workspaces.push(ws);
    }

    store.save(&config)?;

    println!(
        "seed: {} workspace(s) dans {} (work_dir {})",
        count,
        db.display(),
        work_dir
    );
    println!("  → Git remote bare repo: {}", bare_repo.display());
    println!("  → GitHub token (factice): ghp_devtoken1234567890abcdef");
    println!("  → Workflows d'exemple: {}", SAMPLE_WORKFLOWS.len());
    println!("  → Harness CI généré: .github/workflows/n8n-ci.yml, .n8n-tests/*, tests.json");

    Ok(())
}
