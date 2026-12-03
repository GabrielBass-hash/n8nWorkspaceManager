//! First-launch configuration: the wizard's rules, without its dialogs.
//! Port de `src/n8n_launcher/core/first_launch.py`.

use crate::core::config::ConfigStore;
use crate::core::models::AppConfig;
use crate::docker::manager::DockerManager;
use std::time::Duration;
use thiserror::Error;

/// Raised when first-launch setup cannot complete.
#[derive(Debug, Error)]
pub enum SetupWizardError {
    #[error("Docker is not ready: {0}")]
    DockerNotReady(String),
    #[error("Invalid inputs: {0}")]
    InvalidInputs(String),
}

/// Enforce n8n's own password policy (8-64 chars, one number, one uppercase).
pub fn validate_password(password: &str) -> Result<(), SetupWizardError> {
    if password.is_empty() || !(8..=64).contains(&password.len()) {
        return Err(SetupWizardError::InvalidInputs(
            "An owner password of 8 to 64 characters is required".to_string(),
        ));
    }
    if !password.chars().any(|c| c.is_ascii_digit()) {
        return Err(SetupWizardError::InvalidInputs(
            "An owner password must contain at least one number".to_string(),
        ));
    }
    if !password.chars().any(|c| c.is_ascii_uppercase()) {
        return Err(SetupWizardError::InvalidInputs(
            "An owner password must contain at least one uppercase letter".to_string(),
        ));
    }
    Ok(())
}

/// Validate the first-launch inputs and return a new `AppConfig`.
pub fn build_initial_config(
    email: &str,
    password: &str,
    work_dir: &std::path::Path,
) -> Result<AppConfig, SetupWizardError> {
    if email.trim().is_empty() || !email.contains('@') {
        return Err(SetupWizardError::InvalidInputs(
            "A valid owner email is required".to_string(),
        ));
    }
    validate_password(password)?;
    if work_dir.as_os_str().is_empty() {
        return Err(SetupWizardError::InvalidInputs(
            "A work directory is required".to_string(),
        ));
    }
    std::fs::create_dir_all(work_dir).map_err(|e| {
        SetupWizardError::InvalidInputs(format!("Cannot create work directory: {e}"))
    })?;
    Ok(AppConfig::new(
        email.trim().to_string(),
        password.to_string(),
        work_dir.to_path_buf(),
    ))
}

/// Check Docker, build and save the initial config, and return it.
pub fn run_first_launch(
    store: &ConfigStore,
    docker: &DockerManager,
    email: &str,
    password: &str,
    work_dir: &std::path::Path,
) -> Result<AppConfig, SetupWizardError> {
    // Le daemon doit être joignable : tentative de démarrage (Docker Desktop,
    // systemd) si nécessaire avant de valider le wizard.
    docker
        .ensure_daemon(Duration::from_secs(120))
        .map_err(SetupWizardError::DockerNotReady)?;
    let status = docker.check_available();
    if !status.available {
        return Err(SetupWizardError::DockerNotReady(status.message));
    }
    let config = build_initial_config(email, password, work_dir)?;
    store
        .save(&config)
        .map_err(|e| SetupWizardError::InvalidInputs(format!("Cannot save configuration: {e}")))?;
    Ok(config)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::config::ConfigStore;
    use tempfile::tempdir;

    #[test]
    fn test_validate_password_ok() {
        assert!(validate_password("Abcdef12").is_ok());
        assert!(validate_password("AAAAAAAA1").is_ok());
        assert!(
            validate_password("aB1234567890123456789012345678901234567890123456789012345678")
                .is_ok()
        ); // 64
    }

    #[test]
    fn test_validate_password_too_short() {
        let err = validate_password("Ab1").unwrap_err();
        assert!(matches!(err, SetupWizardError::InvalidInputs(_)));
    }

    #[test]
    fn test_validate_password_too_long() {
        let err = validate_password(&format!("A{}1", "b".repeat(64))).unwrap_err(); // 66
        assert!(matches!(err, SetupWizardError::InvalidInputs(_)));
    }

    #[test]
    fn test_validate_password_no_digit() {
        let err = validate_password("Abcdefgh").unwrap_err();
        assert!(matches!(err, SetupWizardError::InvalidInputs(_)));
    }

    #[test]
    fn test_validate_password_no_uppercase() {
        let err = validate_password("abcdefg1").unwrap_err();
        assert!(matches!(err, SetupWizardError::InvalidInputs(_)));
    }

    #[test]
    fn test_validate_password_empty() {
        assert!(validate_password("").is_err());
    }

    #[test]
    fn test_build_initial_config_ok() {
        let dir = tempdir().unwrap();
        let work = dir.path().join("work");
        let config = build_initial_config("owner@example.com", "Password123", &work).unwrap();
        assert_eq!(config.owner_email, "owner@example.com");
        assert!(work.exists());
    }

    #[test]
    fn test_build_initial_config_bad_email() {
        let dir = tempdir().unwrap();
        let err = build_initial_config("not-an-email", "Password123", dir.path()).unwrap_err();
        assert!(matches!(err, SetupWizardError::InvalidInputs(_)));
    }

    #[test]
    fn test_build_initial_config_empty_work_dir() {
        let err =
            build_initial_config("owner@example.com", "Password123", std::path::Path::new(""))
                .unwrap_err();
        assert!(matches!(err, SetupWizardError::InvalidInputs(_)));
    }

    /// Faux binaire `docker` qui répond OK à `--version` et `info`.
    /// Retourne le chemin absolu du faux binaire, avec l'extension appropriée
    /// selon la plateforme (`.bat` sur Windows, rien sur Unix) afin que
    /// `Command::new` puisse l'exécuter sur chaque OS.
    fn fake_docker(tmpdir: &tempfile::TempDir) -> std::path::PathBuf {
        let bindir = tmpdir.path().join("bin");
        std::fs::create_dir_all(&bindir).unwrap();

        #[cfg(target_os = "windows")]
        {
            let script = bindir.join("docker.bat");
            std::fs::write(
                &script,
                r#"@echo off
if "%~1"=="--version" (
    echo Docker version 20.10.0 (fake)
    exit /b 0
)
if "%~1"=="info" (
    exit /b 0
)
exit /b 1
"#,
            )
            .unwrap();
            script
        }

        #[cfg(not(target_os = "windows"))]
        {
            let script = bindir.join("docker");
            std::fs::write(
                &script,
                r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "Docker version 20.10.0 (fake)"; exit 0; fi
if [ "$1" = "info" ]; then exit 0; fi
exit 1
"#,
            )
            .unwrap();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mut perms = std::fs::metadata(&script).unwrap().permissions();
                perms.set_mode(0o755);
                let _ = std::fs::set_permissions(&script, perms);
            }
            script
        }
    }

    #[test]
    fn test_run_first_launch_with_fake_docker() {
        let tmpdir = tempdir().unwrap();
        let script = fake_docker(&tmpdir);
        let db_path = tmpdir.path().join("launcher.db");
        let store = ConfigStore::new(db_path);
        let work_dir = tmpdir.path().join("work");

        // On passe le chemin absolu du faux binaire (et non pas "docker" via
        // PATH) afin d'éviter toute course sur la variable d'environnement
        // PATH entre les tests qui s'exécutent en parallèle.
        let docker = DockerManager::new(script.to_str().unwrap());
        let config = run_first_launch(
            &store,
            &docker,
            "owner@example.com",
            "Password123",
            &work_dir,
        )
        .unwrap();
        assert_eq!(config.owner_email, "owner@example.com");
        assert!(work_dir.exists());
    }

    #[test]
    fn test_run_first_launch_rejects_bad_password() {
        let tmpdir = tempdir().unwrap();
        let script = fake_docker(&tmpdir);
        let db_path = tmpdir.path().join("launcher.db");
        let store = ConfigStore::new(db_path);

        let docker = DockerManager::new(script.to_str().unwrap());
        let err = run_first_launch(&store, &docker, "owner@example.com", "weak", tmpdir.path())
            .unwrap_err();
        assert!(matches!(err, SetupWizardError::InvalidInputs(_)));
    }

    #[test]
    fn test_run_first_launch_docker_not_available() {
        let tmpdir = tempdir().unwrap();
        let db_path = tmpdir.path().join("launcher.db");
        let store = ConfigStore::new(db_path);
        // Commande docker inexistante : ensure_daemon / check_available échouent.
        let docker = DockerManager::new("/definitely/missing/docker");
        let err = run_first_launch(
            &store,
            &docker,
            "owner@example.com",
            "Password123",
            tmpdir.path(),
        )
        .unwrap_err();
        assert!(matches!(err, SetupWizardError::DockerNotReady(_)));
    }
}
