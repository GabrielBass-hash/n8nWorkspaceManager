//! Erreurs typées pour les opérations de workspace.
//!
//! Remplace `Result<(), String>` par une taxonomie permettant au matcher UI de
//! distinguer les branches d'erreur (ex. `matches!(e, WorkspaceOpError::Git(GitError::NotARepo))`).
//!
//! Les secrets (tokens, mots de passe) ne doivent jamais apparaître dans
//! `Debug` ni `Display` (à implémenter via `monitoring::redaction` plus tard).

/// Erreur d'opération Git (clone, pull, push, commit, seed, …).
#[derive(Debug, Clone)]
pub enum GitError {
    /// Le chemin n'est pas un dépôt git.
    NotARepo,
    /// Le dépôt a des modifications non committées.
    Dirty,
    /// Aucune remote configurée.
    NoRemote,
    /// Échec d'une sous-commande git (code de sortie ou stderr).
    Command(String),
    /// Échec d'authentification (token rejeté, 401, …).
    Auth(String),
}

/// Erreur de CI (fichiers de harness, sélection, éligibilité, …).
#[derive(Debug, Clone)]
pub enum CiError {
    /// Le dépôt n'est pas un dépôt git.
    NotARepo,
    /// Le fichier de configuration CI est absent ou illisible.
    ConfigMissing,
    /// Le workflow n'est pas éligible à la CI.
    NotEligible(String),
    /// Échec d'écriture d'un fichier CI.
    Io(String),
}

/// Erreur de base de données workspace (layout, migration, …).
#[derive(Debug, Clone)]
pub enum DbError {
    /// Le workspace n'a pas de base de données (mode NONE).
    NoDatabase,
    /// Aucun fichier de layout trouvé (ni db/schema.sql ni db/migrations/).
    NoLayout,
    /// Échec d'exécution d'une migration (docker compose exec psql).
    Migration(String),
    /// Échec d'accès SQLite.
    Io(String),
}

/// Erreur SSH (connexion, exécution distante, upload, …).
#[derive(Debug, Clone)]
pub enum SshError {
    /// L'hôte distant est injoignable.
    Unreachable(String),
    /// Échec d'authentification SSH (clé refusée, …).
    Auth(String),
    /// Échec d'upload de fichier.
    Upload(String),
    /// Échec d'exécution d'une commande distante.
    Command(String),
}

/// Erreur de publication (`dev → main` via le hook post-receive).
#[derive(Debug, Clone)]
pub enum PublishError {
    /// Aucune remote configurée pour la publication.
    NoRemote,
    /// Timeout dépassé (le hook post-receive est synchrone, 300 s).
    Timeout,
    /// Le hook distant a renvoyé une erreur.
    Hook(String),
}

/// Erreur générale d'opération de workspace, avec `#[from]` depuis toutes les
/// sous-erreurs.
#[derive(Debug, Clone)]
pub enum WorkspaceOpError {
    Git(GitError),
    Ci(CiError),
    Db(DbError),
    Ssh(SshError),
    Publish(PublishError),
    /// Erreur générique sans taxonomie plus précise.
    Other(String),
}

impl std::fmt::Display for GitError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GitError::NotARepo => write!(f, "ce chemin n'est pas un dépôt git"),
            GitError::Dirty => write!(f, "le dépôt a des modifications non committées"),
            GitError::NoRemote => write!(f, "aucune remote configurée"),
            GitError::Command(msg) => write!(f, "erreur git : {msg}"),
            GitError::Auth(msg) => write!(f, "échec d'authentification git : {msg}"),
        }
    }
}

impl std::fmt::Display for CiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CiError::NotARepo => write!(f, "ce chemin n'est pas un dépôt git"),
            CiError::ConfigMissing => write!(f, "fichier de configuration CI absent"),
            CiError::NotEligible(reason) => write!(f, "workflow non éligible à la CI : {reason}"),
            CiError::Io(msg) => write!(f, "erreur d'écriture CI : {msg}"),
        }
    }
}

impl std::fmt::Display for DbError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            DbError::NoDatabase => write!(f, "ce workspace n'a pas de base de données"),
            DbError::NoLayout => write!(f, "aucun fichier de layout trouvé"),
            DbError::Migration(msg) => write!(f, "échec de migration : {msg}"),
            DbError::Io(msg) => write!(f, "erreur d'accès base de données : {msg}"),
        }
    }
}

impl std::fmt::Display for SshError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SshError::Unreachable(host) => write!(f, "hôte distant injoignable : {host}"),
            SshError::Auth(msg) => write!(f, "échec d'authentification SSH : {msg}"),
            SshError::Upload(msg) => write!(f, "échec d'upload : {msg}"),
            SshError::Command(msg) => write!(f, "erreur de commande distante : {msg}"),
        }
    }
}

impl std::fmt::Display for PublishError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PublishError::NoRemote => write!(f, "aucune remote configurée pour la publication"),
            PublishError::Timeout => write!(f, "timeout de publication dépassé"),
            PublishError::Hook(msg) => write!(f, "erreur du hook distant : {msg}"),
        }
    }
}

impl std::fmt::Display for WorkspaceOpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            WorkspaceOpError::Git(e) => write!(f, "git: {e}"),
            WorkspaceOpError::Ci(e) => write!(f, "ci: {e}"),
            WorkspaceOpError::Db(e) => write!(f, "db: {e}"),
            WorkspaceOpError::Ssh(e) => write!(f, "ssh: {e}"),
            WorkspaceOpError::Publish(e) => write!(f, "publish: {e}"),
            WorkspaceOpError::Other(msg) => write!(f, "{msg}"),
        }
    }
}

impl std::error::Error for GitError {}
impl std::error::Error for CiError {}
impl std::error::Error for DbError {}
impl std::error::Error for SshError {}
impl std::error::Error for PublishError {}
impl std::error::Error for WorkspaceOpError {}

impl From<GitError> for WorkspaceOpError {
    fn from(e: GitError) -> Self {
        WorkspaceOpError::Git(e)
    }
}

impl From<CiError> for WorkspaceOpError {
    fn from(e: CiError) -> Self {
        WorkspaceOpError::Ci(e)
    }
}

impl From<DbError> for WorkspaceOpError {
    fn from(e: DbError) -> Self {
        WorkspaceOpError::Db(e)
    }
}

impl From<SshError> for WorkspaceOpError {
    fn from(e: SshError) -> Self {
        WorkspaceOpError::Ssh(e)
    }
}

impl From<PublishError> for WorkspaceOpError {
    fn from(e: PublishError) -> Self {
        WorkspaceOpError::Publish(e)
    }
}

impl From<String> for WorkspaceOpError {
    fn from(s: String) -> Self {
        WorkspaceOpError::Other(s)
    }
}

impl From<anyhow::Error> for WorkspaceOpError {
    fn from(e: anyhow::Error) -> Self {
        WorkspaceOpError::Other(e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_git_error_display_not_a_repo() {
        let e = GitError::NotARepo;
        assert!(!e.to_string().is_empty());
        assert!(e.to_string().contains("dépôt git"));
    }

    #[test]
    fn test_git_error_display_dirty() {
        let e = GitError::Dirty;
        assert!(!e.to_string().is_empty());
        assert!(e.to_string().contains("modifications non committées"));
    }

    #[test]
    fn test_git_error_display_command() {
        let e = GitError::Command("exit code 128".to_string());
        let s = e.to_string();
        assert!(!s.is_empty());
        assert!(s.contains("exit code 128"));
    }

    #[test]
    fn test_git_error_display_auth() {
        let e = GitError::Auth("token expiré".to_string());
        let s = e.to_string();
        assert!(!s.is_empty());
        assert!(s.contains("token expiré"));
    }

    #[test]
    fn test_ci_error_display_not_eligible() {
        let e = CiError::NotEligible("webhook non pinned".to_string());
        let s = e.to_string();
        assert!(!s.is_empty());
        assert!(s.contains("webhook non pinned"));
    }

    #[test]
    fn test_ci_error_display_config_missing() {
        let e = CiError::ConfigMissing;
        assert!(!e.to_string().is_empty());
        assert!(e.to_string().contains("absent"));
    }

    #[test]
    fn test_db_error_display_no_database() {
        let e = DbError::NoDatabase;
        assert!(!e.to_string().is_empty());
        assert!(e.to_string().contains("pas de base de données"));
    }

    #[test]
    fn test_db_error_display_migration() {
        let e = DbError::Migration("conflit de version".to_string());
        let s = e.to_string();
        assert!(!s.is_empty());
        assert!(s.contains("conflit de version"));
    }

    #[test]
    fn test_ssh_error_display_unreachable() {
        let e = SshError::Unreachable("10.0.0.1:22".to_string());
        let s = e.to_string();
        assert!(!s.is_empty());
        assert!(s.contains("10.0.0.1:22"));
    }

    #[test]
    fn test_ssh_error_display_upload() {
        let e = SshError::Upload("disque plein".to_string());
        let s = e.to_string();
        assert!(!s.is_empty());
        assert!(s.contains("disque plein"));
    }

    #[test]
    fn test_publish_error_display_timeout() {
        let e = PublishError::Timeout;
        assert!(!e.to_string().is_empty());
        assert!(e.to_string().contains("timeout"));
    }

    #[test]
    fn test_publish_error_display_no_remote() {
        let e = PublishError::NoRemote;
        assert!(!e.to_string().is_empty());
        assert!(e.to_string().contains("remote"));
    }

    #[test]
    fn test_workspace_op_error_from_git() {
        let e: WorkspaceOpError = GitError::NotARepo.into();
        assert!(matches!(e, WorkspaceOpError::Git(GitError::NotARepo)));
    }

    #[test]
    fn test_workspace_op_error_from_string() {
        let e: WorkspaceOpError = "erreur générique".to_string().into();
        assert!(matches!(e, WorkspaceOpError::Other(msg) if msg == "erreur générique"));
    }

    #[test]
    fn test_workspace_op_error_display() {
        let e: WorkspaceOpError = GitError::Dirty.into();
        let s = e.to_string();
        assert!(!s.is_empty());
        assert!(s.contains("git:"));
    }

    #[test]
    fn test_into_anyhow() {
        use std::convert::TryInto;
        let e: WorkspaceOpError = GitError::NotARepo.into();
        let anyhow_err: anyhow::Error = e.into();
        assert!(!anyhow_err.to_string().is_empty());
    }
}
