//! Écrans TEA.
//!
//! Chaque écran : `State`, `Message`, `update`, `view`. L'application
//! orchestre et route, elle ne duplique ni règles ni styles.

pub mod journal;
pub mod settings;
pub mod wizard;
pub mod workspace_detail;
pub mod workspaces;

/// Écran courant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Screen {
    /// Liste des workspaces.
    Workspaces,
    /// Fiche détaillée d'un workspace (Git / CI / Base / Serveur).
    WorkspaceDetail,
    /// Journal d'événements.
    Journal,
    /// Réglages.
    Settings,
}
