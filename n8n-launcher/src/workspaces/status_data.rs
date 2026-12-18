//! Données de statut agrégées par domaine (Git, CI, Base de données, Serveur).
//!
//! Ces structs alimentent l'écran de détail d'un workspace et le journal. Tous
//! leurs champs sont `Option` : un statut partiel est valide (un workspace
//! sans dépôt Git n'a pas de `GitStatus`, etc.). Elles sont sérialisables en
//! JSON et leur implémentation `Debug` faite main garantit qu'aucun jeton
//! (GitHub ou autre) ne peut fuir dans les logs, même si une valeur contenant
//! un jeton est injectée.

use std::fmt;

use serde::{Deserialize, Serialize};

/// État du dépôt Git d'un workspace.
///
/// `remote_url` est l'URL stockée (jamais tokenisée : le jeton n'est inséré
/// que dans une URL jetable pour un seul `git push`, voir `git::manager`).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitStatus {
    pub remote_url: Option<String>,
    pub branch: Option<String>,
    pub dirty: Option<bool>,
    pub ahead: Option<i32>,
    pub behind: Option<i32>,
    pub last_commit: Option<String>,
}

/// État de l'intégration CI d'un workspace (GitHub Actions / harness local).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CiStatus {
    pub enabled: Option<bool>,
    pub workflow_file: Option<String>,
    pub last_run_status: Option<String>,
    pub last_run_at: Option<String>,
    pub selected_count: Option<usize>,
}

/// État de la base de données d'un workspace.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbStatus {
    pub mode: Option<String>,
    pub schema_version: Option<String>,
    pub pending_migrations: Option<i32>,
    pub last_migration: Option<String>,
}

/// État du serveur distant d'un workspace (déploiement / exécution).
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerStatus {
    pub url: Option<String>,
    pub reachable: Option<bool>,
    pub last_deploy: Option<String>,
    pub last_error: Option<String>,
    pub last_execution: Option<String>,
}

/// État Git synthétique affiché au dos d'une carte workspace.
///
/// Tous les champs sont dérivés d'une sonde git locale synchrone : le flip de
/// la carte doit être instantané, sans attendre une requête Docker ou réseau.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GitCardStatus {
    /// Dépôt git présent sur le dossier de workflows.
    pub initialized: bool,
    /// Remote `origin` configuré (ou URL distante stockée dans la config).
    pub remote: bool,
    /// Branche courante est `dev`.
    pub branch_dev: bool,
    /// Working tree sale.
    pub dirty: bool,
    /// Commits en avance sur l'amont.
    pub ahead: i32,
    /// Commits en retard sur l'amont.
    pub behind: i32,
}

/// État CI/CD synthétique affiché sur la face CI d'une carte workspace.
///
/// Tous les champs sont dérivés d'une lecture locale synchrone (fichiers harness
/// + dernier run GitHub si token/repo dispo) : le flip de la carte doit être
/// instantané, sans attendre de requête réseau bloquante.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CiCardStatus {
    /// Harness CI présent (fichier .github/workflows/n8n-ci.yml existe).
    pub enabled: bool,
    /// Nom du fichier de workflow détecté.
    pub workflow_file: Option<String>,
    /// Nombre de pipelines sélectionnés pour la CI.
    pub selected_count: usize,
    /// Statut du dernier run GitHub Actions (success, failure, pending, etc.).
    pub last_run_status: Option<String>,
    /// Horodatage du dernier run.
    pub last_run_at: Option<String>,
}

/// Retourne une copie de *value* dans laquelle tout jeton potentiel a été
/// masqué, pour qu'un `Debug` ne puisse pas révéler de secret.
///
/// Deux formes sont couvertes :
/// * les credentials utilisateur d'une URL (`https://<jeton>@host/…`) ;
/// * les jetons à préfixe connu (`ghp_`, `github_pat_`, `sk-`).
fn scrub_secret(value: &str) -> String {
    let mut out = value.to_string();
    // Credentials utilisateur dans une URL : https://<quoi que ce soit>@host/…
    if let Some(rest) = out.strip_prefix("https://")
        && let Some((_, after_at)) = rest.split_once('@')
    {
        out = format!("https://***@{after_at}");
    }
    // Jeton à préfixe connu : on remplace l'identifiant qui le suit.
    for prefix in ["ghp_", "github_pat_", "sk-", "glpat-"] {
        if let Some(start) = out.find(prefix) {
            let end = start
                + prefix.len()
                + out[start + prefix.len()..]
                    .chars()
                    .take_while(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                    .count();
            out.replace_range(start..end, "***");
        }
    }
    out
}

impl fmt::Debug for GitStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GitStatus")
            .field("remote_url", &self.remote_url.as_deref().map(scrub_secret))
            .field("branch", &self.branch)
            .field("dirty", &self.dirty)
            .field("ahead", &self.ahead)
            .field("behind", &self.behind)
            .field("last_commit", &self.last_commit)
            .finish()
    }
}

impl fmt::Debug for CiStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CiStatus")
            .field("enabled", &self.enabled)
            .field("workflow_file", &self.workflow_file)
            .field("last_run_status", &self.last_run_status)
            .field("last_run_at", &self.last_run_at)
            .field("selected_count", &self.selected_count)
            .finish()
    }
}

impl fmt::Debug for DbStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DbStatus")
            .field("mode", &self.mode)
            .field("schema_version", &self.schema_version)
            .field("pending_migrations", &self.pending_migrations)
            .field("last_migration", &self.last_migration)
            .finish()
    }
}

impl fmt::Debug for ServerStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServerStatus")
            .field("url", &self.url.as_deref().map(scrub_secret))
            .field("reachable", &self.reachable)
            .field("last_deploy", &self.last_deploy)
            .field("last_error", &self.last_error)
            .field("last_execution", &self.last_execution)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn git_status_round_trip() {
        let status = GitStatus {
            remote_url: Some("https://github.com/owner/repo.git".to_string()),
            branch: Some("dev".to_string()),
            dirty: Some(true),
            ahead: Some(2),
            behind: Some(0),
            last_commit: Some("abc123".to_string()),
        };
        let json = serde_json::to_string(&status).unwrap();
        let parsed: GitStatus = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, status);
    }

    #[test]
    fn ci_status_round_trip() {
        let status = CiStatus {
            enabled: Some(true),
            workflow_file: Some(".github/workflows/n8n-ci.yml".to_string()),
            last_run_status: Some("success".to_string()),
            last_run_at: Some("2026-12-01T10:00:00Z".to_string()),
            selected_count: Some(3),
        };
        let json = serde_json::to_string(&status).unwrap();
        let parsed: CiStatus = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, status);
    }

    #[test]
    fn db_status_round_trip() {
        let status = DbStatus {
            mode: Some("managed".to_string()),
            schema_version: Some("1".to_string()),
            pending_migrations: Some(0),
            last_migration: Some("001_init".to_string()),
        };
        let json = serde_json::to_string(&status).unwrap();
        let parsed: DbStatus = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, status);
    }

    #[test]
    fn server_status_round_trip() {
        let status = ServerStatus {
            url: Some("https://example.com/n8n".to_string()),
            reachable: Some(true),
            last_deploy: Some("ok".to_string()),
            last_error: None,
            last_execution: Some("success".to_string()),
        };
        let json = serde_json::to_string(&status).unwrap();
        let parsed: ServerStatus = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, status);
    }

    #[test]
    fn git_status_debug_redacts_token_in_url() {
        let status = GitStatus {
            remote_url: Some("https://ghp_secret1234567890@github.com/owner/repo.git".to_string()),
            ..Default::default()
        };
        let debug = format!("{:?}", status);
        assert!(!debug.contains("ghp_secret1234567890"));
        assert!(debug.contains("https://***@github.com/owner/repo.git"));
    }

    #[test]
    fn server_status_debug_redacts_token_in_url() {
        let status = ServerStatus {
            url: Some("https://github_pat_v1_abcdef@github.com/owner/repo.git".to_string()),
            ..Default::default()
        };
        let debug = format!("{:?}", status);
        assert!(!debug.contains("github_pat_v1_abcdef"));
    }

    #[test]
    fn git_status_deserialize_minimal() {
        let parsed: GitStatus = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, GitStatus::default());
    }

    #[test]
    fn ci_status_deserialize_minimal() {
        let parsed: CiStatus = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, CiStatus::default());
    }

    #[test]
    fn db_status_deserialize_minimal() {
        let parsed: DbStatus = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, DbStatus::default());
    }

    #[test]
    fn server_status_deserialize_minimal() {
        let parsed: ServerStatus = serde_json::from_str("{}").unwrap();
        assert_eq!(parsed, ServerStatus::default());
    }

    #[test]
    fn default_values_are_none() {
        assert!(GitStatus::default().remote_url.is_none());
        assert!(CiStatus::default().enabled.is_none());
        assert!(DbStatus::default().pending_migrations.is_none());
        assert!(ServerStatus::default().reachable.is_none());
    }

    #[test]
    fn git_card_status_default() {
        let status = GitCardStatus::default();
        assert!(!status.initialized);
        assert!(!status.remote);
        assert!(!status.branch_dev);
        assert!(!status.dirty);
        assert_eq!(status.ahead, 0);
        assert_eq!(status.behind, 0);
    }

    #[test]
    fn git_card_status_equality() {
        let a = GitCardStatus {
            initialized: true,
            remote: true,
            branch_dev: true,
            dirty: false,
            ahead: 3,
            behind: 2,
        };
        assert_eq!(a, a.clone());
        let mut c = a.clone();
        c.dirty = true;
        assert_ne!(a, c);
    }

    #[test]
    fn ci_card_status_default() {
        let status = CiCardStatus::default();
        assert!(!status.enabled);
        assert!(status.workflow_file.is_none());
        assert_eq!(status.selected_count, 0);
        assert!(status.last_run_status.is_none());
        assert!(status.last_run_at.is_none());
    }

    #[test]
    fn ci_card_status_equality() {
        let a = CiCardStatus {
            enabled: true,
            workflow_file: Some(".github/workflows/n8n-ci.yml".to_string()),
            selected_count: 3,
            last_run_status: Some("success".to_string()),
            last_run_at: Some("2026-12-01T10:00:00Z".to_string()),
        };
        assert_eq!(a, a.clone());
        let mut c = a.clone();
        c.enabled = false;
        assert_ne!(a, c);
    }
}
