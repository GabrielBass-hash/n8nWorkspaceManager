//! Identifiants de widget explicites (`widget::Id`) pour testabilité MCP/a11y.
//!
//! `widget::Id::new` exige un `&'static str`. On réutilise ces constantes.
//! Les boutons iced 0.14 n'exposent pas `.id()` ; on les matche par texte
//! ou on les wrappe dans un `container.id(...)`.

/// `widget::Id` statique.
pub fn wid(s: &'static str) -> iced::widget::Id {
    iced::widget::Id::new(s)
}

// --- Navigation --------------------------------------------------------------
/// Nav Workspaces.
pub const NAV_WORKSPACES: &str = "nav-workspaces";
/// Nav Journal.
pub const NAV_JOURNAL: &str = "nav-journal";
/// Nav Réglages.
pub const NAV_SETTINGS: &str = "nav-settings";

// --- Workspaces --------------------------------------------------------------
/// Champ recherche.
pub const SEARCH_WORKSPACES: &str = "search-workspaces";
/// Grille des workspaces.
pub const WORKSPACES_GRID: &str = "workspaces-grid";
/// Zone contenu scrollable.
pub const CONTENT_SCROLL: &str = "content-scroll";
/// Filtre « Tous ».
pub const FILTER_ALL: &str = "filter-all";
/// Filtre « Arrêtés ».
pub const FILTER_STOPPED: &str = "filter-stopped";
/// Filtre « En marche ».
pub const FILTER_RUNNING: &str = "filter-running";
/// Filtre « Démarrage ».
pub const FILTER_STARTING: &str = "filter-starting";
/// Filtre « Erreurs ».
pub const FILTER_ERROR: &str = "filter-error";
/// Modale suppression.
pub const MODAL_DELETE: &str = "modal-delete";
/// Modale création.
pub const MODAL_CREATE: &str = "modal-create";
/// Nom de création.
pub const CREATE_NAME: &str = "create-name";
/// Port de création.
pub const CREATE_PORT: &str = "create-port";
/// Dossier de création.
pub const CREATE_DIR: &str = "create-dir";
/// Postgres managé création.
pub const CREATE_MANAGED: &str = "create-managed";

// --- Journal -----------------------------------------------------------------
/// Champ recherche journal.
pub const SEARCH_JOURNAL: &str = "search-journal";
/// Liste journal.
pub const JOURNAL_LIST: &str = "journal-list";
/// Filtre de niveau : tous.
pub const JOURNAL_LEVEL_ALL: &str = "journal-level-all";
/// Filtre de niveau : info.
pub const JOURNAL_LEVEL_INFO: &str = "journal-level-info";
/// Filtre de niveau : warning.
pub const JOURNAL_LEVEL_WARN: &str = "journal-level-warn";
/// Filtre de niveau : erreur.
pub const JOURNAL_LEVEL_ERROR: &str = "journal-level-error";

// --- Ajout des ids pour le wizard --------------------------------------------
/// Champ email du wizard.
pub const WIZARD_EMAIL: &str = "wizard-email";
/// Champ mot de passe du wizard.
pub const WIZARD_PASSWORD: &str = "wizard-password";
/// Champ dossier de travail du wizard.
pub const WIZARD_DIR: &str = "wizard-dir";
/// Bouton « Terminer la configuration ».
pub const WIZARD_FINISH: &str = "wizard-finish";

// --- Réglages ----------------------------------------------------------------
/// Token GitHub.
pub const TOKEN_INPUT: &str = "token-input";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_wid_builds_static_id() {
        assert_eq!(wid(SEARCH_WORKSPACES), iced::widget::Id::new(SEARCH_WORKSPACES));
    }
}
