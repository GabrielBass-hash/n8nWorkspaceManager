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
