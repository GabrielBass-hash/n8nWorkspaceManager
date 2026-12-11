//! Dev only: prépare la config du banc d'essai visuel (`scripts/dev-visual.sh`).
//!
//! Écrit `AppConfig` + N workspaces STOPPED dans la config isolée désignée par
//! `XDG_CONFIG_HOME` / `XDG_DATA_HOME`, et dans un dossier de travail imposé par
//! `N8N_LAUNCHER_VISUAL_WORK_DIR`. Aucun effet sur la config réelle : le script
//! appelant isole les `XDG_*` et refuse de tourner sans ces variables.
//!
//! Usage : `cargo run --example seed_dev_config -- [N]`

use std::path::PathBuf;

use n8n_launcher::core::config::ConfigStore;
use n8n_launcher::core::models::{AppConfig, DbConfig, DbMode, Workspace};
use n8n_launcher::core::paths;

/// Port du premier workspace de démonstration.
const FIRST_PORT: u16 = 5678;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let count: usize = std::env::args()
        .nth(1)
        .map(|raw| raw.parse())
        .transpose()?
        .unwrap_or(2);

    // Garde-fous : jamais la config ni un dossier de travail réels.
    let work_dir = std::env::var("N8N_LAUNCHER_VISUAL_WORK_DIR")
        .map_err(|_| "N8N_LAUNCHER_VISUAL_WORK_DIR est requis (bac à sable)")?;
    let sandbox = std::env::var("XDG_CONFIG_HOME")
        .map_err(|_| "XDG_CONFIG_HOME est requis (bac à sable)")?;
    if !work_dir.contains("n8n-launcher-visual") && !work_dir.starts_with(&sandbox) {
        return Err(format!("dossier de travail hors bac à sable : {work_dir}").into());
    }

    let db: PathBuf = paths::launcher_db()?;
    if let Some(parent) = db.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let store = ConfigStore::new(db.clone());

    let mut config = AppConfig::new(
        "dev@example.com".to_string(),
        "Password123".to_string(),
        PathBuf::from(&work_dir),
    );
    for index in 0..count {
        let id = format!("dev-{}", index + 1);
        let workflows_dir = PathBuf::from(&work_dir).join(&id);
        std::fs::create_dir_all(workflows_dir.join("n8nPipelines"))?;
        config.workspaces.push(Workspace::new(
            id,
            format!("Workspace démo {}", index + 1),
            workflows_dir,
            FIRST_PORT + index as u16,
            DbConfig::new(DbMode::NONE),
        ));
    }
    store.save(&config)?;

    println!(
        "seed: {} workspace(s) dans {} (work_dir {work_dir})",
        count,
        db.display()
    );
    Ok(())
}
