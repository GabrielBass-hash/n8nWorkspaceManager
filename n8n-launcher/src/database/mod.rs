//! Database module: credentials, layout, migrations.
//! Port de `src/n8n_launcher/database/`.

pub mod credentials;
pub mod layout;
pub mod migrations;

/// Indique si le dossier de workflows déclare un schéma ou des migrations.
///
/// Délègue à [`layout::has_db_layout`] : une seule détection, utilisée par le
/// manager et les tests. Le stub précédent renvoyait toujours `false`, ce qui
/// masquait un vrai `db/schema.sql`.
pub fn has_db_layout(workflows_dir: &std::path::Path) -> bool {
    layout::has_db_layout(workflows_dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn test_has_db_layout_delegue() {
        let tmpdir = tempfile::tempdir().unwrap();
        assert!(!has_db_layout(tmpdir.path()));
        let db_dir = tmpdir.path().join("db");
        fs::create_dir_all(&db_dir).unwrap();
        fs::write(db_dir.join("schema.sql"), "-- schema").unwrap();
        assert!(has_db_layout(tmpdir.path()));
    }
}
