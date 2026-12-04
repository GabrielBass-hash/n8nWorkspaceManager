//! Résolution du token GitHub.
//! Port de `src/n8n_launcher/github/auth.rs`.

use std::io::Write;
use std::process::{Command, Stdio};

/// Ordre de priorité pour la résolution du jeton GitHub :
/// 1. le jeton configuré (saisi et persiste dans la config du launcher) ;
/// 2. `gh auth token` si l'outil `gh` est présent dans le PATH ;
/// 3. `git credential fill` pour `protocol=https` / `host=github.com`.
///
/// Le jeton n'est jamais écrit dans une configuration git : il est résolu en
/// mémoire à chaque appel.
///
/// Résout un token GitHub utilisable pour les opérations distantes (push vers
/// un remote HTTPS, API GitHub, etc.).
///
/// Retourne ``None`` quand aucune des sources ne fournit de jeton.
pub fn resolve_github_token(configured: Option<&str>) -> Option<String> {
    // 1. Priorité absolue au jeton configuré dans la config du launcher.
    if let Some(token) = configured
        && !token.is_empty()
    {
        return Some(token.to_string());
    }

    // 2. `gh auth token`, si l'outil `gh` est disponible et authentifié.
    if let Ok(output) = Command::new("gh")
        .args(["auth", "token"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        && output.status.success()
    {
        let token = String::from_utf8_lossy(&output.stdout).trim().to_string();
        if !token.is_empty() {
            return Some(token);
        }
    }

    // 3. Fallback : `git credential fill` sur https://github.com.
    let input = "protocol=https\nhost=github.com\n";
    if let Ok(mut child) = Command::new("git")
        .args(["credential", "fill"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    {
        if let Some(mut stdin) = child.stdin.take() {
            let _ = stdin.write_all(input.as_bytes());
            let _ = stdin.flush();
            drop(stdin);
        }
        if let Ok(output) = child.wait_with_output()
            && output.status.success()
        {
            for line in String::from_utf8_lossy(&output.stdout).lines() {
                if let Some((key, value)) = line.split_once('=')
                    && key.trim() == "password"
                {
                    let token = value.trim();
                    if !token.is_empty() {
                        return Some(token.to_string());
                    }
                }
            }
        }
    }

    None
}

/// Vrai si un accès GitHub est disponible : soit un jeton configuré non vide,
/// soit `gh auth token` qui réussit.
///
/// Contrairement à `resolve_github_token`, on n'interroge **pas**
/// `git credential fill` : cette commande peut bloquer en attendant un helper
/// interactif, ce qui est inacceptable depuis `refresh()` (appelé sur chaque
/// action UI). On se limite donc aux deux sources rapides et non interactives.
pub fn github_access_configured(configured: Option<&str>) -> bool {
    if configured.is_some_and(|t| !t.trim().is_empty()) {
        return true;
    }
    Command::new("gh")
        .args(["auth", "token"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .is_ok_and(|out| {
            out.status.success() && !String::from_utf8_lossy(&out.stdout).trim().is_empty()
        })
}

/// URL GitHub pré-remplie pour créer un token personnel classique avec les
/// scopes nécessaires au launcher.
///
/// `repo` couvre la création de dépôt et les push ; `workflow` autorise les
/// fichiers GitHub Actions générés par `workspaces/ci.rs` ; `read:org` permet
/// de lister les dépôts d'organisation. Le `description` facilite l'identification
/// du token dans les réglages GitHub de l'utilisateur.
pub fn token_creation_url() -> String {
    "https://github.com/settings/tokens/new\
     ?scopes=repo,workflow,read:org\
     &description=n8n-launcher"
        .to_string()
}

/// Supprime un dépôt distant GitHub via `gh repo delete --yes`.
///
/// *remote_url* doit désigner un dépôt GitHub (HTTPS ou SSH). *token* est
/// transmis à `gh` via `GH_TOKEN` ; il n'est jamais écrit sur disque.
///
/// Best effort côté appelant : retourne `Err` si l'URL n'est pas un dépôt
/// GitHub ou si `gh` échoue, sans paniquer.
pub fn gh_delete_repo(remote_url: &str, token: &str) -> Result<(), String> {
    gh_delete_repo_with("gh", remote_url, token)
}

/// Variante injectable de [`gh_delete_repo`] pour les tests.
///
/// `gh_bin` est le chemin du binaire `gh` à exécuter ; en production c'est
/// simplement `"gh"` (résolu via `PATH`).
pub(crate) fn gh_delete_repo_with(
    gh_bin: &str,
    remote_url: &str,
    token: &str,
) -> Result<(), String> {
    let slug = crate::workspaces::ci::github_repo_path(Some(remote_url))
        .ok_or_else(|| format!("URL de dépôt GitHub non reconnue : {remote_url}"))?;
    let output = Command::new(gh_bin)
        .args(["repo", "delete", "--yes", &slug])
        .env("GH_TOKEN", token)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| format!("`gh` introuvable ou non exécutable : {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let lower = stderr.to_lowercase();
        // Supprimer un dépôt déjà absent est idempotent : l'objectif de
        // cohérence (pas de distant sans local) est déjà atteint.
        if lower.contains("not found") || lower.contains("could not resolve") {
            Ok(())
        } else if stderr.is_empty() {
            Err(format!(
                "`gh repo delete {slug}` a échoué ({})",
                output.status
            ))
        } else {
            Err(stderr)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Crée un faux binaire `gh` qui consigne ses arguments et sort avec *code*.
    #[cfg(unix)]
    fn fake_gh(tmpdir: &tempfile::TempDir, code: i32) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = tmpdir.path().join("gh");
        let args_file = tmpdir.path().join("gh-args.txt");
        let script = format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > '{}'\nexit {}\n",
            args_file.display(),
            code
        );
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[cfg(unix)]
    #[test]
    fn test_gh_delete_repo_calls_gh_with_slug_https() {
        let tmpdir = tempfile::tempdir().unwrap();
        let gh = fake_gh(&tmpdir, 0);
        gh_delete_repo_with(
            gh.to_str().unwrap(),
            "https://github.com/owner/repo.git",
            "tok",
        )
        .unwrap();
        let args = std::fs::read_to_string(tmpdir.path().join("gh-args.txt")).unwrap();
        assert!(args.contains("repo"));
        assert!(args.contains("delete"));
        assert!(args.contains("--yes"));
        assert!(args.contains("owner/repo"));
    }

    #[cfg(unix)]
    #[test]
    fn test_gh_delete_repo_calls_gh_with_slug_ssh() {
        let tmpdir = tempfile::tempdir().unwrap();
        let gh = fake_gh(&tmpdir, 0);
        gh_delete_repo_with(gh.to_str().unwrap(), "git@github.com:owner/repo.git", "tok").unwrap();
        let args = std::fs::read_to_string(tmpdir.path().join("gh-args.txt")).unwrap();
        assert!(args.contains("owner/repo"));
    }

    #[test]
    fn test_gh_delete_repo_rejects_non_github_url() {
        let result = gh_delete_repo_with("/definitely/missing/gh", "not-a-url", "tok");
        assert!(result.is_err());
        assert!(result.unwrap_err().contains("non reconnue"));
    }

    #[cfg(unix)]
    #[test]
    fn test_gh_delete_repo_returns_error_when_gh_fails() {
        let tmpdir = tempfile::tempdir().unwrap();
        let gh = fake_gh(&tmpdir, 1);
        let result = gh_delete_repo_with(
            gh.to_str().unwrap(),
            "https://github.com/owner/repo.git",
            "tok",
        );
        assert!(result.is_err());
    }

    #[cfg(unix)]
    #[test]
    fn test_gh_delete_repo_treats_not_found_as_success() {
        use std::os::unix::fs::PermissionsExt;
        let tmpdir = tempfile::tempdir().unwrap();
        let path = tmpdir.path().join("gh");
        std::fs::write(&path, "#!/bin/sh\necho 'HTTP 404: Not Found' >&2\nexit 1\n").unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        let result = gh_delete_repo_with(
            path.to_str().unwrap(),
            "https://github.com/owner/repo.git",
            "tok",
        );
        assert!(result.is_ok());
    }

    #[test]
    fn test_resolve_github_token_configured_priority() {
        // Le jeton configuré l'emporte sur toute autre source (gh, git
        // credential), quelle que soit l'environnement d'exécution.
        let token = resolve_github_token(Some("ghp_configured"));
        assert_eq!(token.as_deref(), Some("ghp_configured"));
    }

    #[test]
    fn test_resolve_github_token_empty_configured_falls_through_sans_panique() {
        // Une chaîne configurée vide est traitée comme l'absence de
        // configuration : la résolution passe aux sources environnantes (gh,
        // git credential) sans paniquer.
        let _ = resolve_github_token(Some(""));
        let _ = resolve_github_token(None);
    }

    #[test]
    fn test_resolve_github_token_returns_owned_string() {
        let token = resolve_github_token(Some("tok"));
        assert_eq!(token, Some("tok".to_string()));
    }

    #[test]
    fn test_github_access_configured_with_token() {
        // Un jeton configuré non vide suffit, sans dépendre de `gh`/git présents
        // sur l'hôte de test.
        assert!(github_access_configured(Some("ghp_configured")));
    }

    #[test]
    fn test_github_access_configured_empty_is_safe_without_gh() {
        // Chaîne vide / None : on retombe sur `gh auth token`. Selon l'hôte le
        // résultat varie, mais l'appel ne doit jamais paniquer.
        let _ = github_access_configured(Some(""));
        let _ = github_access_configured(Some("   "));
        let _ = github_access_configured(None);
    }

    #[test]
    fn test_token_creation_url_contains_scopes_and_description() {
        let url = token_creation_url();
        assert!(url.starts_with("https://github.com/settings/tokens/new?"));
        assert!(url.contains("scopes=repo,workflow,read:org"));
        assert!(url.contains("description=n8n-launcher"));
        assert!(!url.contains(char::is_whitespace));
    }
}
