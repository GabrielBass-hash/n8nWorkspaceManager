//! Persistent application configuration, stored in SQLite.
//! Port de `src/n8n_launcher/core/config.py`.

use crate::core::models::AppConfig;
use serde_json::Value;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Raised when launcher configuration cannot be read or written.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("La configuration du launcher n'existe pas")]
    NotFound,
    #[error("Invalid launcher configuration: {0}")]
    Invalid(String),
    #[error("Could not save launcher configuration: {0}")]
    SaveError(String),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS workspaces (
    id   TEXT PRIMARY KEY,
    data TEXT NOT NULL
);
";

/// Clés de la table `meta`, dans l'ordre où `store_meta` les écrit et où `read`
/// les relit.
///
/// `workspaces` n'en fait pas partie : il vit dans sa propre table (un JSON par
/// ligne) et `read` l'ajoute séparément au payload. Le garder hors de cette
/// liste évite de sérialiser un tableau entier dans une colonne `value`.
const APP_KEYS: &[&str] = &["owner_email", "owner_password", "work_dir", "github_token"];
const SCHEMA_VERSION: i32 = 1;
const BUSY_TIMEOUT_MS: u32 = 10_000;

/// Valeur stockée dans `meta` pour une clé de [`APP_KEYS`].
///
/// Invariant « "" <=> None » sur `github_token` :
///   - écriture : `None` est stocké sous `""` (la colonne `value` est `NOT NULL`,
///     jamais de SQL NULL) ;
///   - lecture  : `""` est relu comme `None` (voir `ConfigStore::read`).
///     Ainsi un token effacé ne revient jamais comme `Some("")`.
fn meta_value(config: &AppConfig, key: &str) -> String {
    match key {
        "owner_email" => config.owner_email.clone(),
        "owner_password" => config.owner_password.clone(),
        "work_dir" => config.work_dir.to_string_lossy().to_string(),
        "github_token" => config.github_token.as_deref().unwrap_or("").to_string(),
        _ => String::new(),
    }
}

/// Sérialise les méta du launcher en paires clé/valeur pour le stockage, une
/// entrée par clé de [`APP_KEYS`].
fn store_meta(config: &AppConfig) -> Vec<(String, String)> {
    APP_KEYS
        .iter()
        .map(|key| ((*key).to_string(), meta_value(config, key)))
        .collect()
}

/// Load and save `AppConfig` to a SQLite database.
pub struct ConfigStore {
    path: PathBuf,
    legacy_json: Option<PathBuf>,
}

impl Clone for ConfigStore {
    fn clone(&self) -> Self {
        Self {
            path: self.path.clone(),
            legacy_json: self.legacy_json.clone(),
        }
    }
}

impl ConfigStore {
    pub fn new<P: Into<PathBuf>>(path: P) -> Self {
        Self {
            path: path.into(),
            legacy_json: None,
        }
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn load(&self) -> Result<AppConfig, ConfigError> {
        if !self.path.exists() {
            if let Some(legacy) = &self.legacy_json {
                if legacy.exists() {
                    self.migrate_legacy()?;
                } else {
                    return Err(ConfigError::NotFound);
                }
            } else {
                return Err(ConfigError::NotFound);
            }
        }
        let conn = self.connect()?;
        self.read(&conn)
    }

    pub fn save(&self, config: &AppConfig) -> Result<(), ConfigError> {
        let mut conn = self.connect()?;
        let tx = conn.transaction()?;
        self.write(&tx, config)?;
        tx.commit()?;
        // Les sidecars WAL (-wal / -shm) sont créés par SQLite au commit, avec
        // l'umask du processus : il faut les restreindre après chaque écriture.
        restrict_db_files(&self.path)?;
        Ok(())
    }

    pub fn mutate<T, F>(&self, f: F) -> Result<T, ConfigError>
    where
        F: FnOnce(&mut AppConfig) -> T,
    {
        if !self.path.exists() {
            if let Some(legacy) = &self.legacy_json {
                if legacy.exists() {
                    self.migrate_legacy()?;
                } else {
                    return Err(ConfigError::NotFound);
                }
            } else {
                return Err(ConfigError::NotFound);
            }
        }
        let mut conn = self.connect()?;
        let tx = conn.transaction()?;
        let mut config = self.read(&tx)?;
        let result = f(&mut config);
        self.write(&tx, &config)?;
        tx.commit()?;
        restrict_db_files(&self.path)?;
        Ok(result)
    }

    pub fn export_json(&self, target: &Path) -> Result<(), ConfigError> {
        let config = self.load()?;
        let json = serde_json::to_string_pretty(&config.to_value()).map_err(|e| {
            ConfigError::SaveError(format!("Could not serialize configuration: {e}"))
        })?;
        std::fs::create_dir_all(target.parent().unwrap_or(Path::new(".")))?;
        std::fs::write(target, json).map_err(|e| ConfigError::SaveError(e.to_string()))?;
        Ok(())
    }

    pub fn close(&self) -> Result<(), ConfigError> {
        // No persistent connection to close; no-op for API compatibility.
        Ok(())
    }

    /// Ouvre (et migre) la base `launcher.db`.
    ///
    /// Public pour le benchmark FEAT-12 : l'ouverture est le coût dominant d'un
    /// `load`/`save`, et le mesurer isolément évite de confondre le coût SQLite
    /// avec celui de la sérialisation des workspaces.
    pub fn connect(&self) -> Result<rusqlite::Connection, ConfigError> {
        restrict_dir(self.path.parent().unwrap_or(Path::new(".")))?;
        let conn = rusqlite::Connection::open(&self.path)?;
        config_pragma(&conn, "PRAGMA journal_mode=WAL")?;
        config_pragma(&conn, &format!("PRAGMA busy_timeout={BUSY_TIMEOUT_MS}"))?;
        config_pragma(&conn, "PRAGMA synchronous=NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        restrict_db_files(&self.path)?;
        Ok(conn)
    }

    fn read(&self, conn: &rusqlite::Connection) -> Result<AppConfig, ConfigError> {
        let mut meta_map: std::collections::HashMap<String, String> =
            std::collections::HashMap::new();
        let mut stmt = conn.prepare("SELECT key, value FROM meta")?;
        let rows = stmt.query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?;
        for row in rows {
            let (k, v) = row?;
            meta_map.insert(k, v);
        }

        if !meta_map.contains_key("owner_email") {
            return Err(ConfigError::Invalid(
                "Configuration launcher vide ou incomplète".to_string(),
            ));
        }

        let mut payload = serde_json::Map::new();
        for key in APP_KEYS {
            let value = match meta_map.get(*key) {
                // Invariant « "" <=> None » sur github_token : une valeur
                // stockée vide (token effacé) est relue comme None.
                Some(v) if *key == "github_token" && v.is_empty() => Value::Null,
                Some(v) => Value::String(v.clone()),
                None => Value::Null,
            };
            payload.insert((*key).to_string(), value);
        }
        // `workspaces` est hors de `APP_KEYS` : il vit dans sa propre table.
        payload.insert(
            "workspaces".to_string(),
            serde_json::to_value(self.read_workspaces(conn)?)
                .map_err(|e| ConfigError::Invalid(e.to_string()))?,
        );

        let config: AppConfig = serde_json::from_value(Value::Object(payload))
            .map_err(|e| ConfigError::Invalid(format!("Invalid launcher configuration: {e}")))?;
        Ok(config)
    }

    fn read_workspaces(&self, conn: &rusqlite::Connection) -> Result<Vec<Value>, ConfigError> {
        let mut stmt = conn.prepare("SELECT data FROM workspaces ORDER BY rowid")?;
        let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
        let mut workspaces = Vec::new();
        for row in rows {
            let data = row?;
            workspaces.push(
                serde_json::from_str(&data)
                    .map_err(|e| ConfigError::Invalid(format!("Invalid workspace data: {e}")))?,
            );
        }
        Ok(workspaces)
    }

    fn write(&self, conn: &rusqlite::Connection, config: &AppConfig) -> Result<(), ConfigError> {
        let previous: std::collections::HashMap<String, String> = {
            let mut stmt = conn.prepare("SELECT id, data FROM workspaces")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut map = std::collections::HashMap::new();
            for row in rows {
                let (id, data) = row?;
                map.insert(id, data);
            }
            map
        };

        let current: std::collections::HashMap<String, String> = config
            .workspaces
            .iter()
            .map(|ws| {
                (
                    ws.id.clone(),
                    serde_json::to_string(&ws.to_value()).unwrap(),
                )
            })
            .collect();

        for (key, value) in store_meta(config) {
            conn.execute(
                "INSERT INTO meta(key, value) VALUES(?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [&key, &value],
            )?;
        }

        for (workspace_id, data) in &current {
            if previous.get(workspace_id) != Some(data) {
                conn.execute(
                    "INSERT INTO workspaces(id, data) VALUES(?, ?) ON CONFLICT(id) DO UPDATE SET data = excluded.data",
                    [workspace_id, data],
                )?;
            }
        }

        for workspace_id in previous.keys() {
            if !current.contains_key(workspace_id) {
                conn.execute("DELETE FROM workspaces WHERE id = ?", [workspace_id])?;
            }
        }

        conn.execute(
            "INSERT INTO meta(key, value) VALUES('schema_version', ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [&SCHEMA_VERSION.to_string()],
        )?;

        Ok(())
    }

    fn migrate_legacy(&self) -> Result<(), ConfigError> {
        let legacy = self
            .legacy_json
            .as_deref()
            .ok_or_else(|| ConfigError::NotFound)?;
        let content =
            std::fs::read_to_string(legacy).map_err(|e| ConfigError::Invalid(e.to_string()))?;
        let config: AppConfig =
            serde_json::from_str(&content).map_err(|e| ConfigError::Invalid(e.to_string()))?;
        let mut conn = self.connect()?;
        let tx = conn.transaction()?;
        self.write(&tx, &config)?;
        tx.commit()?;
        restrict_db_files(&self.path)?;
        tracing::info!(
            "Migrated legacy config {} to SQLite database {}",
            legacy.display(),
            self.path.display()
        );
        Ok(())
    }

    /// Backup an unreadable config aside.
    pub fn backup_unreadable(&self) -> Result<(), ConfigError> {
        let timestamp = chrono::Utc::now().format("%Y%m%d-%H%M%S");
        let file_name = self.path.file_name().unwrap().to_string_lossy();
        let backup = self
            .path
            .with_file_name(format!("{file_name}.corrupt-{timestamp}"));
        std::fs::rename(&self.path, &backup).map_err(|e| {
            tracing::warn!("Configuration illisible : aucune sauvegarde créée ({e})");
            ConfigError::Io(e)
        })?;
        tracing::warn!(
            "Configuration illisible : copie de sauvegarde créée sous {} (elle contient vos identifiants — ne la partagez pas)",
            backup.display()
        );
        Ok(())
    }
}

fn config_pragma(conn: &rusqlite::Connection, sql: &str) -> Result<(), ConfigError> {
    match conn.query_row(sql, [], |_| Ok(())) {
        Ok(()) => Ok(()),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(()),
        Err(e) => Err(ConfigError::Sqlite(e)),
    }
}

fn restrict_dir(path: &Path) -> Result<(), ConfigError> {
    std::fs::create_dir_all(path).map_err(ConfigError::Io)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o700);
        std::fs::set_permissions(path, perms).map_err(ConfigError::Io)?;
    }
    Ok(())
}

fn restrict_db_files(path: &Path) -> Result<(), ConfigError> {
    restrict_file(path)?;
    for suffix in ["-wal", "-shm"] {
        let sidecar = PathBuf::from(format!("{}{}", path.display(), suffix));
        if sidecar.exists() {
            restrict_file(&sidecar)?;
        }
    }
    Ok(())
}

fn restrict_file(_path: &Path) -> Result<(), ConfigError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(_path, perms).map_err(ConfigError::Io)?;
    }
    Ok(())
}

impl AppConfig {
    pub fn to_value(&self) -> Value {
        serde_json::to_value(self).unwrap_or(Value::Null)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::{DbConfig, DbMode, Workspace};
    use std::path::PathBuf;

    #[cfg(unix)]
    use libc;

    fn test_config_store(tmpdir: &std::path::Path) -> ConfigStore {
        ConfigStore::new(tmpdir.join("launcher.db"))
    }

    #[test]
    fn test_save_and_load_config() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = test_config_store(tmpdir.path());

        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        store.save(&config).unwrap();

        let loaded = store.load().unwrap();
        assert_eq!(loaded.owner_email, "owner@example.com");
        assert_eq!(loaded.owner_password, "Password123");
        assert_eq!(loaded.work_dir, tmpdir.path().join("work"));
    }

    #[test]
    fn test_github_token_none_stays_none() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = test_config_store(tmpdir.path());
        let mut config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        config.github_token = None;
        store.save(&config).unwrap();

        assert_eq!(store.load().unwrap().github_token, None);
    }

    #[test]
    fn test_github_token_empty_string_normalized_on_read() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = test_config_store(tmpdir.path());
        let mut config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        // Une écriture directe de "" (chemin legacy) doit être relue comme None.
        config.github_token = Some("".to_string());
        store.save(&config).unwrap();

        assert_eq!(store.load().unwrap().github_token, None);
    }

    #[test]
    fn test_github_token_value_preserved() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = test_config_store(tmpdir.path());
        let mut config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        config.github_token = Some("ghp_x".to_string());
        store.save(&config).unwrap();

        assert_eq!(store.load().unwrap().github_token.as_deref(), Some("ghp_x"));
    }

    #[test]
    fn test_github_token_mutate_to_none() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = test_config_store(tmpdir.path());
        let mut config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        config.github_token = Some("tok".to_string());
        store.save(&config).unwrap();

        store.mutate(|c| c.github_token = None).unwrap();
        assert_eq!(store.load().unwrap().github_token, None);
    }

    #[test]
    fn test_github_token_roundtrip_is_idempotent() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = test_config_store(tmpdir.path());
        let mut config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        config.github_token = None;
        store.save(&config).unwrap();

        let loaded = store.load().unwrap();
        assert_eq!(loaded.github_token, None);
        store.save(&loaded).unwrap();
        assert_eq!(store.load().unwrap().github_token, None);
    }

    #[test]
    fn test_load_missing_config_returns_not_found() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = test_config_store(tmpdir.path());

        let result = store.load();
        assert!(matches!(result, Err(ConfigError::NotFound)));
    }

    #[test]
    fn test_mutate_adds_workspace() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = test_config_store(tmpdir.path());

        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        store.save(&config).unwrap();

        let workspace = Workspace::new(
            "ws-1".to_string(),
            "Test WS".to_string(),
            PathBuf::from("/tmp/ws1"),
            5678,
            DbConfig::new(DbMode::NONE),
        );

        let result = store
            .mutate(|config| {
                config.workspaces.push(workspace.clone());
                workspace.id.clone()
            })
            .unwrap();

        assert_eq!(result, "ws-1");

        let loaded = store.load().unwrap();
        assert_eq!(loaded.workspaces.len(), 1);
        assert_eq!(loaded.workspaces[0].id, "ws-1");
    }

    #[test]
    fn test_export_json() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = test_config_store(tmpdir.path());

        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        store.save(&config).unwrap();

        let export_path = tmpdir.path().join("export.json");
        store.export_json(&export_path).unwrap();

        assert!(export_path.exists());
        let content = std::fs::read_to_string(&export_path).unwrap();
        let parsed: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert_eq!(parsed["owner_email"], "owner@example.com");
    }

    #[test]
    fn test_config_error_display() {
        let err = ConfigError::NotFound;
        assert_eq!(err.to_string(), "La configuration du launcher n'existe pas");

        let err = ConfigError::Invalid("test".to_string());
        assert_eq!(err.to_string(), "Invalid launcher configuration: test");
    }

    #[test]
    fn test_restrict_file_permissions() {
        let tmpdir = tempfile::tempdir().unwrap();
        let file = tmpdir.path().join("test.txt");
        std::fs::write(&file, "hello").unwrap();

        restrict_file(&file).unwrap();

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let meta = file.metadata().unwrap();
            let mode = meta.permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    fn db_path(tmpdir: &tempfile::TempDir) -> PathBuf {
        tmpdir.path().join("launcher.db")
    }

    fn db_sidecars(db: &Path) -> Vec<PathBuf> {
        vec![
            db.to_path_buf(),
            PathBuf::from(format!("{}-wal", db.display())),
            PathBuf::from(format!("{}-shm", db.display())),
        ]
    }

    #[cfg(unix)]
    fn assert_db_files_0600(db: &Path) {
        use std::os::unix::fs::PermissionsExt;
        for path in db_sidecars(db) {
            if path.exists() {
                let mode = path.metadata().unwrap().permissions().mode() & 0o777;
                assert_eq!(mode, 0o600, "{:?} n'est pas en 0600 (mode {mode:o})", path);
            }
        }
    }

    #[test]
    fn test_restrict_db_files_on_missing_file_does_not_panic() {
        let tmpdir = tempfile::tempdir().unwrap();
        let missing = tmpdir.path().join("nonexistent.db");
        assert!(!missing.exists());
        // Ne doit pas paniquer sur un fichier (ni des sidecars) absent.
        let _ = restrict_db_files(&missing);
    }

    /// Crée les sidecars `-wal` et `-shm` avec des droits permissifs (0o644)
    /// sous umask 0o000, pour simuler le sidecar que SQLite aurait créé au
    /// commit avec un umask permissif.
    #[cfg(unix)]
    fn create_permissive_sidecars(db: &Path) {
        use std::os::unix::fs::PermissionsExt;
        let old_mask = unsafe { libc::umask(0o000) };
        for suffix in ["-wal", "-shm"] {
            let sidecar = PathBuf::from(format!("{}{}", db.display(), suffix));
            std::fs::write(&sidecar, b"").unwrap();
            let perms = std::fs::Permissions::from_mode(0o644);
            std::fs::set_permissions(&sidecar, perms).unwrap();
        }
        unsafe { libc::umask(old_mask) };
    }

    #[test]
    fn test_save_restricts_preexisting_sidecars() {
        let tmpdir = tempfile::tempdir().unwrap();
        let _db = db_path(&tmpdir);

        let store = test_config_store(tmpdir.path());
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        store.save(&config).unwrap();

        // Simule un -wal / -shm laissé par SQLite avec des droits trop larges.
        #[cfg(unix)]
        create_permissive_sidecars(&_db);

        // Un second save() doit restreindre les sidecars créés au commit.
        store.save(&config).unwrap();
        #[cfg(unix)]
        assert_db_files_0600(&_db);
    }

    #[test]
    fn test_mutate_restricts_preexisting_sidecars() {
        let tmpdir = tempfile::tempdir().unwrap();
        let _db = db_path(&tmpdir);

        let store = test_config_store(tmpdir.path());
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        store.save(&config).unwrap();

        #[cfg(unix)]
        create_permissive_sidecars(&_db);

        let workspace = Workspace::new(
            "ws-1".to_string(),
            "Test WS".to_string(),
            PathBuf::from("/tmp/ws1"),
            5678,
            DbConfig::new(DbMode::NONE),
        );
        store
            .mutate(|config| config.workspaces.push(workspace))
            .unwrap();
        #[cfg(unix)]
        assert_db_files_0600(&_db);
    }

    #[test]
    fn test_save_with_umask_zero_restricts_all_db_files() {
        let tmpdir = tempfile::tempdir().unwrap();
        let db = db_path(&tmpdir);

        // Premier save : crée les tables (le -wal éventuel est restreint par
        // l'appel de connect()).
        let store = test_config_store(tmpdir.path());
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        store.save(&config).unwrap();

        // Connexion garde-active en WAL avec une lecture, pour que le -wal
        // créé par le second save() survive à la fermeture de sa connexion.
        let keepalive = rusqlite::Connection::open(&db).unwrap();
        keepalive.execute_batch("PRAGMA journal_mode=WAL").unwrap();
        keepalive
            .query_row("SELECT count(*) FROM meta", [], |_| Ok(()))
            .ok();

        #[cfg(unix)]
        {
            // umask 0o000 : le -wal créé par le commit du second save()
            // hériterait de droits larges s'il n'est pas restreint après le
            // commit (ce qui arrive sur main aujourd'hui).
            let old_mask = unsafe { libc::umask(0o000) };
            store.save(&config).unwrap();
            unsafe { libc::umask(old_mask) };
        }

        drop(keepalive);

        #[cfg(unix)]
        assert_db_files_0600(&db);
    }

    #[test]
    fn test_migrate_legacy_imports_json_into_sqlite() {
        let tmpdir = tempfile::tempdir().unwrap();
        let legacy = tmpdir.path().join("config.json");
        std::fs::write(
            &legacy,
            r#"{"owner_email":"legacy@example.com","owner_password":"Pass123","work_dir":"/tmp/legacy-work","github_token":"ghp_legacy","workspaces":[]}"#,
        )
        .unwrap();

        let db_path = tmpdir.path().join("launcher.db");
        assert!(!db_path.exists());

        let mut store = test_config_store(tmpdir.path());
        store.path = db_path.clone();
        store.legacy_json = Some(legacy);

        let loaded = store.load().unwrap();
        assert_eq!(loaded.owner_email, "legacy@example.com");
        assert_eq!(loaded.github_token.as_deref(), Some("ghp_legacy"));
        assert!(
            db_path.exists(),
            "migration should have created the SQLite database"
        );
    }

    #[test]
    fn test_backup_unreadable_renames_corrupt_config() {
        let tmpdir = tempfile::tempdir().unwrap();
        let db_path = tmpdir.path().join("launcher.db");
        std::fs::write(&db_path, "not a sqlite database").unwrap();

        let mut store = test_config_store(tmpdir.path());
        store.path = db_path.clone();

        store.backup_unreadable().unwrap();

        assert!(
            !db_path.exists(),
            "the corrupt file should have been renamed away"
        );
        let backups: Vec<_> = std::fs::read_dir(tmpdir.path())
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .contains("launcher.db.corrupt-")
            })
            .collect();
        assert_eq!(backups.len(), 1, "exactly one backup should be created");
    }

    #[test]
    fn test_save_creates_missing_parent_directory() {
        let tmpdir = tempfile::tempdir().unwrap();
        let nested = tmpdir.path().join("a").join("b").join("launcher.db");
        assert!(!nested.parent().unwrap().exists());

        let store = ConfigStore::new(&nested);
        let config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        store.save(&config).unwrap();
        assert!(nested.exists(), "save should create the parent directory");

        let loaded = store.load().unwrap();
        assert_eq!(loaded.owner_email, "owner@example.com");
    }

    #[test]
    fn test_config_pragma_surfaces_sql_errors() {
        let tmpdir = tempfile::tempdir().unwrap();
        let conn = rusqlite::Connection::open(tmpdir.path().join("pragma.db")).unwrap();
        let result = config_pragma(&conn, "SELECT * FROM table_that_does_not_exist_xyz");
        assert!(
            result.is_err(),
            "config_pragma should not swallow SQL errors"
        );
    }
}
