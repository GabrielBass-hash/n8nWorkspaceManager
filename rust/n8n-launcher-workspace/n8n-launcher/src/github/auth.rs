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

#[cfg(test)]
mod tests {
    use super::*;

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
}
