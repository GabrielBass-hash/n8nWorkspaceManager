//! Ouverture d'une URL dans le navigateur par défaut du système.
//!
//! Un simple lancement de processus suffit : cela évite d'ajouter une crates
//! supplémentaire pour une seule action, et conserve le comportement natif de
//! chaque plateforme (onglet existant réutilisé par Chrome/Safari/Firefox).
//!
//! Le mode "application de bureau" (`open_app_mode`) lance Chromium sans
//! barre d'adresse ni onglets (`--app`) avec un profil utilisateur dédié par
//! workspace, et retourne le handle du processus pour détecter sa fermeture
//! (clic sur la croix).
//!
//! Le profil est persistant dans le répertoire de configuration du launcher
//! (`config_dir()/browser/<workspace_id>`), ce qui évite les problèmes de
//! mmap dans `/tmp` (erreurs `puffin`) et conserve les préférences.

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::core::paths;

pub mod cdp;

/// Ouvre *url* dans le navigateur par défaut.
pub fn open_url(url: &str) -> Result<(), String> {
    let (program, args) = open_command(url, std::env::consts::OS);
    let status = Command::new(program)
        .args(args)
        .status()
        .map_err(|e| format!("Impossible d'ouvrir le navigateur ({program}) : {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("Le navigateur a refusé d'ouvrir {url}"))
    }
}

/// Commande à lancer pour *system*, sans rien exécuter.
///
/// Isolée de `open_url` pour pouvoir être testée sur n'importe quel hôte.
pub fn open_command<'a>(url: &'a str, system: &str) -> (&'static str, Vec<&'a str>) {
    match system {
        "windows" => ("cmd", vec!["/C", "start", "", url]),
        "macos" => ("open", vec![url]),
        _ => ("xdg-open", vec![url]),
    }
}

/// Résout le chemin de l'exécutable Chromium/Chrome pour *system*.
///
/// Cherche dans l'ordre :
/// 1. l'exécutable `chromium` / `chrome` / `google-chrome` dans le `PATH`,
/// 2. les emplacements d'application connus (macOS : `/Applications/...`,
///    Homebrew ; Linux : `/usr/bin/...` ; Windows : `Program Files`).
///
/// Retourne `None` si aucun n'est trouvé.
pub fn resolve_chromium_executable(system: &str) -> Option<String> {
    // 1. Cherche dans le PATH.
    for name in [
        "chromium",
        "chromium-browser",
        "google-chrome",
        "chrome",
        "google-chrome-stable",
    ] {
        if let Ok(path) = std::env::var("PATH") {
            for dir in path.split(':') {
                let candidate = std::path::Path::new(dir).join(name);
                if candidate.is_file() {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        if let Ok(meta) = candidate.metadata()
                            && meta.permissions().mode() & 0o111 != 0
                        {
                            return Some(candidate.to_string_lossy().to_string());
                        }
                    }
                    #[cfg(not(unix))]
                    {
                        return Some(candidate.to_string_lossy().to_string());
                    }
                }
            }
        }
    }

    // 2. Emplacements fixes connus par plateforme.
    match system {
        "macos" => {
            let candidates: &[&str] = &[
                "/Applications/Chromium.app/Contents/MacOS/Chromium",
                "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
                // Homebrew cask (Apple Silicon + Intel)
                "/opt/homebrew/Caskroom/chromium/*/Chromium.app/Contents/MacOS/Chromium",
                "/usr/local/Caskroom/chromium/*/Chromium.app/Contents/MacOS/Chromium",
            ];
            for pattern in candidates {
                if let Ok(entries) = glob::glob(pattern) {
                    for entry in entries.flatten() {
                        if entry.is_file() {
                            return Some(entry.to_string_lossy().to_string());
                        }
                    }
                }
            }
            // Essayez aussi la commande `chromium` ou `google-chrome` directe
            // (Homebrew met parfois un binaire dans le PATH, déjà testé plus haut,
            // mais on tente les noms Homebrew spécifiques).
            for name in ["chromium", "google-chrome"] {
                if let Ok(path) = std::env::var("PATH") {
                    for dir in path.split(':') {
                        let candidate = std::path::Path::new(dir).join(name);
                        if candidate.is_file() {
                            return Some(candidate.to_string_lossy().to_string());
                        }
                    }
                }
            }
            None
        }
        "windows" => {
            let candidates: &[&str] = &[
                r"C:\Program Files\Chromium\Application\chrome.exe",
                r"C:\Program Files (x86)\Chromium\Application\chrome.exe",
                r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe",
            ];
            for candidate in candidates {
                let p = std::path::Path::new(candidate);
                if p.is_file() {
                    return Some(candidate.to_string());
                }
            }
            None
        }
        _ => {
            // Linux et autres : cherchez dans /usr/bin, /usr/local/bin.
            let candidates: &[&str] = &[
                "/usr/bin/chromium",
                "/usr/bin/chromium-browser",
                "/usr/bin/google-chrome",
                "/usr/local/bin/chromium",
                "/usr/local/bin/chromium-browser",
            ];
            for candidate in candidates {
                let p = std::path::Path::new(candidate);
                if p.is_file() {
                    return Some(candidate.to_string());
                }
            }
            None
        }
    }
}

/// Ouvre *url* en mode « application de bureau » (sans barre d'adresse, sans
/// onglets, sans barre de recherche) dans Chromium/Chrome, avec un profil
/// utilisateur dédié par workspace pour éviter les collisions entre
/// instances.
///
/// Le thème CSS *theme_css* est injecté via CDP (Chrome DevTools Protocol)
/// dans chaque page chargée, assurant la cohérence visuelle avec le launcher.
///
/// Retourne le handle du processus (`tokio::process::Child`) pour que
/// l'appelant puisse détecter sa fermeture (fenêtre Croix).
pub fn open_app_mode(
    url: &str,
    profile_name: &str,
    theme_css: &str,
) -> Result<tokio::process::Child, String> {
    let system = std::env::consts::OS;
    let program = resolve_chromium_executable(system).ok_or_else(|| {
        format!(
            "Chromium introuvable sur {system} : installez-le pour ouvrir n8n sans barre de recherche"
        )
    })?;

    let profile_path = profile_dir(profile_name)?;

    // Nettoyer le fichier DevToolsActivePort périmé d'une session précédente,
    // sinon Chromium ne créera pas un nouveau port de debug.
    let _ = std::fs::remove_file(profile_path.join("DevToolsActivePort"));

    let mut cmd = tokio::process::Command::new(&program);
    cmd.args(app_args(url, &profile_path));
    if let Some(theme) = gtk_theme_for_platform() {
        cmd.env("GTK_THEME", theme);
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Impossible de lancer {program} en mode app : {e}"))?;

    // Lancer l'injecteur CDP dans un thread dédié (bloquant, pas tokio),
    // pour ne pas bloquer l'UI et survivre indépendamment.
    let profile_path_owned = profile_path.clone();
    let theme_css_owned = theme_css.to_owned();
    std::thread::spawn(move || {
        if let Err(e) = cdp::inject_theme(&profile_path_owned, &theme_css_owned) {
            tracing::warn!("CDP theme injection failed: {e}");
        }
    });

    Ok(child)
}

/// Retourne la valeur de `GTK_THEME` à forcer sur Linux si l'utilisateur
/// ne l'a pas déjà définie. `None` sur les autres plateformes.
fn gtk_theme_for_platform() -> Option<String> {
    gtk_theme_for(
        std::env::consts::OS,
        std::env::var_os("GTK_THEME").is_some(),
    )
}

/// Décision pure, isolée de l'environnement pour être testable.
fn gtk_theme_for(system: &str, has_override: bool) -> Option<String> {
    if system == "linux" && !has_override {
        Some("Adwaita:dark".to_string())
    } else {
        None
    }
}

/// Répertoire de profil utilisateur dédié à un workspace (persistant).
fn profile_dir(profile_name: &str) -> Result<PathBuf, String> {
    Ok(paths::browser_profile_dir()?.join(profile_name))
}

/// Arguments passés à Chromium en mode app.
///
/// `--app=URL` (avec le signe `=`) est obligatoire pour que Chrome reconnaisse
/// le mode application de bureau. Sur macOS, une instance Chrome déjà ouverte
/// intercepte le lancement et ignore ces flags : on doit forcer une nouvelle
/// instance avec `-n` via la commande `open`, mais cela nous prive du suivi de
/// processus. On lance donc le binaire directement avec un profil utilisateur
/// dédié qui force une nouvelle instance.
pub fn app_args<'a>(url: &'a str, profile_path: &Path) -> Vec<String> {
    let data_dir = profile_path.to_string_lossy().to_string();
    vec![
        format!("--app={url}"),
        "--user-data-dir".to_string(),
        data_dir,
        "--no-first-run".to_string(),
        "--force-dark-mode".to_string(),
        "--disable-component-update".to_string(),
        "--remote-debugging-port=0".to_string(),
        "--remote-allow-origins=*".to_string(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_open_command_uses_native_launcher() {
        let url = "http://localhost:5678";
        assert_eq!(open_command(url, "linux"), ("xdg-open", vec![url]));
        assert_eq!(open_command(url, "macos"), ("open", vec![url]));
        let (program, args) = open_command(url, "windows");
        assert_eq!(program, "cmd");
        assert!(args.contains(&url));
    }

    #[test]
    fn test_app_args_contains_all_flags() {
        let url = "http://localhost:5678";
        let profile = PathBuf::from("/tmp/test-profile");
        let args = app_args(url, &profile);
        assert!(args.iter().any(|a| a.starts_with("--app=")));
        assert!(args.iter().any(|a| a == "--user-data-dir"));
        assert!(args.iter().any(|a| a.contains("test-profile")));
        assert!(args.iter().any(|a| a == "--no-first-run"));
        assert!(args.iter().any(|a| a == "--force-dark-mode"));
        assert!(args.iter().any(|a| a == "--disable-component-update"));
        assert!(args.iter().any(|a| a == "--remote-debugging-port=0"));
        assert!(args.iter().any(|a| a == "--remote-allow-origins=*"));
    }

    #[test]
    fn test_profile_dir_uses_config_dir() {
        let dir = profile_dir("ws-1").unwrap();
        assert!(dir.to_string_lossy().contains("n8n-launcher"));
        assert!(dir.to_string_lossy().contains("browser"));
        assert!(dir.to_string_lossy().contains("ws-1"));
        assert!(!dir.to_string_lossy().contains("tmp"));
    }

    #[test]
    fn test_app_args_contains_expected_order() {
        let url = "http://localhost:5678";
        let profile = PathBuf::from("/tmp/ws-x");
        let args = app_args(url, &profile);
        let app_idx = args.iter().position(|a| a.starts_with("--app=")).unwrap();
        let data_idx = args.iter().position(|a| a == "--user-data-dir").unwrap();
        assert!(app_idx < data_idx);
        assert!(data_idx < args.len() - 1);
    }

    #[test]
    fn test_gtk_theme_only_on_linux() {
        assert_eq!(
            gtk_theme_for("linux", false),
            Some("Adwaita:dark".to_string())
        );
        assert_eq!(gtk_theme_for("linux", true), None);
        assert_eq!(gtk_theme_for("macos", false), None);
        assert_eq!(gtk_theme_for("windows", false), None);
    }
}
