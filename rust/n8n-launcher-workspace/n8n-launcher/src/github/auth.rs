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
