//! GitHub REST API client.
//! Port de `src/n8n_launcher/github/api.py`.

use crate::github::GitHubError;
use crate::n8n::exports::{JSON_RECURSION_LIMIT, parse_json_limited};
use reqwest::blocking::{Client, Response};
use reqwest::header::{ACCEPT, AUTHORIZATION, HeaderMap, HeaderValue, USER_AGENT};
use serde_json::Value;
use std::time::Duration;

impl From<reqwest::Error> for GitHubError {
    fn from(e: reqwest::Error) -> Self {
        GitHubError {
            status_code: e.status().map(|s| s.as_u16()),
            message: format!("requête GitHub impossible : {e}"),
        }
    }
}

/// Réduit un chemin ``.github/workflows/x.yml`` à son nom de fichier bare.
pub fn workflow_name(workflow_file: &str) -> String {
    workflow_file
        .rsplit('/')
        .next()
        .unwrap_or(workflow_file)
        .to_string()
}

/// Construit le chemin d'URL ``owner/repo`` attendu par GitHub.
/// Le slash entre owner et repo reste littéral ; seuls les deux segments sont
/// encodés pour les caractères spéciaux.
pub fn repo_url_path(repo_path: &str) -> String {
    let (owner, repo) = repo_path.split_once('/').unwrap_or((repo_path, ""));
    format!("{}/{}", url_encode(owner), url_encode(repo))
}

/// Encodage URL d'un segment de chemin sans encoder le slash.
fn url_encode(s: &str) -> String {
    urlencoding::encode(s).to_string()
}

/// Client authentifié par token pour l'API REST GitHub.
pub struct GitHubClient {
    base_url: String,
    token: String,
    _timeout: Duration,
    client: Client,
}

impl GitHubClient {
    /// Crée un client pour *token* avec le *timeout* donné.
    pub fn new(token: &str, timeout_secs: u64) -> Result<Self, GitHubError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(timeout_secs))
            .build()
            .map_err(|e| GitHubError {
                status_code: None,
                message: format!("impossible de créer le client HTTP : {e}"),
            })?;
        Ok(Self {
            base_url: "https://api.github.com".to_string(),
            token: token.to_string(),
            _timeout: Duration::from_secs(timeout_secs),
            client,
        })
    }

    /// En-têtes envoyés avec chaque requête (auth + version API).
    fn headers(&self) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(
            ACCEPT,
            HeaderValue::from_static("application/vnd.github+json"),
        );
        headers.insert(
            reqwest::header::HeaderName::from_static("x-github-api-version"),
            HeaderValue::from_static("2022-11-28"),
        );
        headers.insert(USER_AGENT, HeaderValue::from_static("n8n-launcher"));
        headers.insert(
            AUTHORIZATION,
            HeaderValue::from_str(&format!("Bearer {}", self.token)).unwrap(),
        );
        headers
    }

    /// Requête JSON retournant un objet (dict), avec un corps JSON optionnel.
    fn request_json(
        &self,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value, GitHubError> {
        let url = format!("{}{}", self.base_url, path);
        let mut req = self
            .client
            .request(method.parse::<reqwest::Method>().unwrap(), &url)
            .headers(self.headers());
        if let Some(b) = body {
            req = req.json(b);
        }
        let response: Response = req.send().map_err(GitHubError::from)?;

        let status = response.status();
        if !status.is_success() {
            return Err(GitHubError {
                status_code: Some(status.as_u16()),
                message: error_message(&response),
            });
        }

        let text = response.text().map_err(|e| GitHubError {
            status_code: Some(status.as_u16()),
            message: format!("impossible de lire le corps de la réponse GitHub : {e}"),
        })?;
        parse_json_limited(&text, JSON_RECURSION_LIMIT).map_err(|e| GitHubError {
            status_code: Some(status.as_u16()),
            message: format!("GitHub a renvoyé un JSON illisible : {e}"),
        })
    }

    /// Requête retournant une liste JSON (top-level array).
    fn request_json_list(&self, method: &str, path: &str) -> Result<Value, GitHubError> {
        let value = self.request_json(method, path, None)?;
        if !value.is_array() {
            return Err(GitHubError {
                status_code: None,
                message: "GitHub a renvoyé une réponse inattendue".to_string(),
            });
        }
        Ok(value)
    }

    /// Requête retournant le texte brut (raw body).
    fn request_text(&self, method: &str, path: &str) -> Result<String, GitHubError> {
        let url = format!("{}{}", self.base_url, path);
        let response: Response = self
            .client
            .request(method.parse::<reqwest::Method>().unwrap(), &url)
            .headers(self.headers())
            .send()
            .map_err(GitHubError::from)?;

        let status = response.status();
        if !status.is_success() {
            return Err(GitHubError {
                status_code: Some(status.as_u16()),
                message: error_message(&response),
            });
        }

        response.text().map_err(GitHubError::from)
    }

    /// Requête dont le succès ne transporte pas de body (dispatch, patch).
    fn _request_action(&self, method: &str, path: &str) -> Result<(), GitHubError> {
        let url = format!("{}{}", self.base_url, path);
        let response: Response = self
            .client
            .request(method.parse::<reqwest::Method>().unwrap(), &url)
            .headers(self.headers())
            .send()
            .map_err(GitHubError::from)?;

        let status = response.status();
        if !(status.is_success() || status.as_u16() == 202 || status.as_u16() == 204) {
            return Err(GitHubError {
                status_code: Some(status.as_u16()),
                message: error_message(&response),
            });
        }
        Ok(())
    }
}

/// Retourne l'identifiant du compte authentifié (valide le token).
pub fn github_owner(client: &GitHubClient) -> Result<String, GitHubError> {
    let payload = client.request_json("GET", "/user", None)?;
    let login = payload.get("login").and_then(|v| v.as_str());
    match login {
        Some(login) if !login.is_empty() => Ok(login.to_string()),
        _ => Err(GitHubError {
            status_code: None,
            message: "GitHub n'a pas renvoyé l'identifiant du compte".to_string(),
        }),
    }
}

/// Liste les dépôts visibles pour le compte authentifié.
pub fn list_user_repos(client: &GitHubClient) -> Result<Vec<Value>, GitHubError> {
    let payload = client.request_json_list(
        "GET",
        "/user/repos?per_page=100&sort=updated&affiliation=owner,collaborator,organization_member",
    )?;
    Ok(payload
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_object().cloned().map(Value::Object))
                .collect()
        })
        .unwrap_or_default())
}

/// Normalise un nom de dépôt créé par le projet : kebab-case minuscule,
/// sans camelCase ni PascalCase.
///
/// Les frontières de mot camelCase/PascalCase (`monRepo`, `MonRepo`,
/// `HTTPServer`, `monREPO`) deviennent des tirets ; les caractères non
/// alphanumériques sont remplacés par `-` ; les tirets consécutifs sont
/// fusionnés et les bords sont nettoyés. Un nom vide retombe sur
/// `n8n-workspace`. Pur et testé.
pub fn normalize_repo_name(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    let mut last_dash = false;
    for (i, &ch) in chars.iter().enumerate() {
        if ch.is_ascii_alphanumeric() {
            // Frontière camelCase / PascalCase avant une majuscule.
            if ch.is_ascii_uppercase() && !out.is_empty() && !last_dash {
                let prev = chars[i - 1];
                let after_lower = prev.is_ascii_lowercase();
                let acronym_end = prev.is_ascii_uppercase()
                    && chars.get(i + 1).is_some_and(|n| n.is_ascii_lowercase());
                if after_lower || acronym_end {
                    out.push('-');
                }
            }
            out.push(ch.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "n8n-workspace".to_string()
    } else {
        trimmed
    }
}

/// Crée un dépôt et retourne son URL HTTPS propre (sans token).
///
/// Le nom du dépôt est normalisé avec [`normalize_repo_name`] : les dépôts
/// créés par le projet ne prennent pas le camelCase.
pub fn create_repo(
    client: &GitHubClient,
    name: &str,
    private: bool,
    description: Option<&str>,
    owner: Option<&str>,
) -> Result<String, GitHubError> {
    let name = normalize_repo_name(name);
    let account = owner
        .map(|o| o.to_string())
        .or_else(|| github_owner(client).ok())
        .unwrap_or_default();

    let path = match owner {
        Some(o) => format!("/orgs/{}/repos", repo_url_path(o)),
        None => "/user/repos".to_string(),
    };

    let mut body = serde_json::json!({"name": name, "private": private});
    if let Some(desc) = description {
        body.as_object_mut()
            .unwrap()
            .insert("description".to_string(), Value::String(desc.to_string()));
    }
    let _: Value = client.request_json("POST", &path, Some(&body))?;
    Ok(format!("https://github.com/{account}/{name}.git"))
}

/// Vérifie si un dépôt existe déjà pour le compte authentifié.
///
/// Retourne `true` si le dépôt existe, `false` s'il est absent (404). Toute
/// autre erreur (401, réseau, …) est propagée. Permet de réutiliser un dépôt
/// déjà créé au lieu d'en recréer un et d'échouer sur « name already exists ».
pub fn repo_exists(
    client: &GitHubClient,
    name: &str,
    owner: Option<&str>,
) -> Result<bool, GitHubError> {
    let account = owner
        .map(|o| o.to_string())
        .or_else(|| github_owner(client).ok())
        .unwrap_or_default();
    let path = format!("/repos/{}/{}", url_encode(&account), url_encode(name));
    match client.request_json("GET", &path, None) {
        Ok(_) => Ok(true),
        Err(e) if e.status_code == Some(404) => Ok(false),
        Err(e) => Err(e),
    }
}

/// Liste les branches d'un dépôt.
pub fn list_repo_branches(
    client: &GitHubClient,
    repo_path: &str,
) -> Result<Vec<String>, GitHubError> {
    let payload = client.request_json_list(
        "GET",
        &format!("/repos/{}/branches?per_page=100", repo_url_path(repo_path)),
    )?;
    let mut names: Vec<String> = payload
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|v| {
                    v.as_object()
                        .and_then(|o| o.get("name"))
                        .and_then(|n| n.as_str())
                        .filter(|n| !n.is_empty())
                        .map(|n| n.to_string())
                })
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names.dedup();
    Ok(names)
}

/// Retourne les runs récents d'un workflow (du plus récent au plus ancien).
pub fn list_workflow_runs(
    client: &GitHubClient,
    repo_path: &str,
    workflow_file: &str,
) -> Result<Vec<Value>, GitHubError> {
    let workflow_id = urlencoding::encode(&workflow_name(workflow_file)).to_string();
    let payload = client.request_json(
        "GET",
        &format!(
            "/repos/{}/actions/workflows/{}/runs?per_page=20",
            repo_url_path(repo_path),
            workflow_id
        ),
        None,
    )?;
    let runs = payload.get("workflow_runs").and_then(|v| v.as_array());
    match runs {
        Some(arr) => Ok(arr.clone()),
        None => Err(GitHubError {
            status_code: None,
            message: "GitHub n'a pas renvoyé la liste des runs".to_string(),
        }),
    }
}

/// Retourne les jobs d'un run de workflow.
pub fn list_run_jobs(
    client: &GitHubClient,
    repo_path: &str,
    run_id: &str,
) -> Result<Vec<Value>, GitHubError> {
    let payload = client.request_json(
        "GET",
        &format!(
            "/repos/{}/actions/runs/{}/jobs?per_page=100",
            repo_url_path(repo_path),
            run_id
        ),
        None,
    )?;
    let jobs = payload.get("jobs").and_then(|v| v.as_array());
    match jobs {
        Some(arr) => Ok(arr.clone()),
        None => Err(GitHubError {
            status_code: None,
            message: "GitHub n'a pas renvoyé la liste des jobs".to_string(),
        }),
    }
}

/// Télécharge le log brut (text/plain) d'un job terminé.
pub fn fetch_job_logs(
    client: &GitHubClient,
    repo_path: &str,
    job_id: &str,
) -> Result<String, GitHubError> {
    client.request_text(
        "GET",
        &format!(
            "/repos/{}/actions/jobs/{}/logs",
            repo_url_path(repo_path),
            job_id
        ),
    )
}

/// Déclenche un run ``workflow_dispatch`` de *workflow_file* sur *ref*.
pub fn dispatch_workflow(
    client: &GitHubClient,
    repo_path: &str,
    workflow_file: &str,
    ref_: &str,
    inputs: Option<&Value>,
) -> Result<(), GitHubError> {
    let workflow_id = urlencoding::encode(&workflow_name(workflow_file)).to_string();
    let mut payload = serde_json::json!({"ref": ref_});
    if let Some(inputs) = inputs
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert("inputs".to_string(), inputs.clone());
    }
    let _: Value = client.request_json(
        "POST",
        &format!(
            "/repos/{}/actions/workflows/{}/dispatches",
            repo_url_path(repo_path),
            workflow_id
        ),
        Some(&payload),
    )?;
    Ok(())
}

/// Pointe la branche par défaut d'un dépôt vers *branch*.
pub fn set_default_branch(
    client: &GitHubClient,
    repo_path: &str,
    branch: &str,
) -> Result<(), GitHubError> {
    let payload = serde_json::json!({"default_branch": branch});
    let _: Value = client.request_json(
        "PATCH",
        &format!("/repos/{}", repo_url_path(repo_path)),
        Some(&payload),
    )?;
    Ok(())
}

/// Construit un message lisible à partir d'une réponse GitHub non-2xx.
fn error_message(response: &Response) -> String {
    let base = format!(
        "GitHub a refusé la requête (HTTP {})",
        response.status().as_u16()
    );
    base
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    #[test]
    fn test_normalize_repo_name_kebab_case() {
        // Pas de camelCase ni PascalCase : kebab-case minuscule.
        assert_eq!(normalize_repo_name("monWorkspace"), "mon-workspace");
        assert_eq!(normalize_repo_name("MonWorkspace"), "mon-workspace");
        assert_eq!(normalize_repo_name("mon-WORKSPACE"), "mon-workspace");
        assert_eq!(normalize_repo_name("HTTPServer"), "http-server");
        assert_eq!(normalize_repo_name("monREPO"), "mon-repo");
        assert_eq!(
            normalize_repo_name("Mon Workspace N8N"),
            "mon-workspace-n8n"
        );
        assert_eq!(normalize_repo_name("N8N"), "n8n");
        assert_eq!(normalize_repo_name("mon_repo"), "mon-repo");
        assert_eq!(normalize_repo_name("  Projet  #1  "), "projet-1");
        assert_eq!(normalize_repo_name("Mon-Repo"), "mon-repo");
        assert_eq!(normalize_repo_name("--mon--repo--"), "mon-repo");
        // Idempotent.
        assert_eq!(
            normalize_repo_name(&normalize_repo_name("monWorkspace")),
            "mon-workspace"
        );
    }

    #[test]
    fn test_normalize_repo_name_empty_fallback() {
        assert_eq!(normalize_repo_name(""), "n8n-workspace");
        assert_eq!(normalize_repo_name("   "), "n8n-workspace");
        assert_eq!(normalize_repo_name("--"), "n8n-workspace");
        assert_eq!(normalize_repo_name("###"), "n8n-workspace");
    }

    struct MockGitHubServer {
        _thread: Option<std::thread::JoinHandle<()>>,
        _stop: Arc<AtomicBool>,
        port: u16,
    }

    impl MockGitHubServer {
        fn new(routes: HashMap<String, (u16, String)>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            listener.set_nonblocking(true).unwrap();
            let routes = Arc::new(Mutex::new(routes));
            let stop = Arc::new(AtomicBool::new(false));
            let thread = {
                let routes = routes.clone();
                let stop = stop.clone();
                std::thread::spawn(move || {
                    loop {
                        if stop.load(Ordering::SeqCst) {
                            break;
                        }
                        match listener.accept() {
                            Ok((mut stream, _)) => {
                                let _ = stream.set_nonblocking(false);
                                let routes = routes.clone();
                                std::thread::spawn(move || {
                                    let mut buf = [0u8; 8192];
                                    let _ = stream.read(&mut buf);
                                    let req = String::from_utf8_lossy(&buf);
                                    let path = req
                                        .lines()
                                        .next()
                                        .and_then(|l| l.split_whitespace().nth(1))
                                        .unwrap_or("/");
                                    let (status, body) =
                                        routes.lock().unwrap().get(path).cloned().unwrap_or((
                                            404,
                                            r#"{"message":"not found"}"#.to_string(),
                                        ));
                                    let resp = format!(
                                        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                        body.len(),
                                        body
                                    );
                                    let _ = stream.write_all(resp.as_bytes());
                                });
                            }
                            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                                std::thread::sleep(Duration::from_millis(10));
                            }
                            Err(_) => break,
                        }
                    }
                })
            };
            Self {
                _thread: Some(thread),
                _stop: stop,
                port,
            }
        }

        fn url(&self) -> String {
            format!("http://127.0.0.1:{}", self.port)
        }
    }

    impl Drop for MockGitHubServer {
        fn drop(&mut self) {
            self._stop.store(true, Ordering::SeqCst);
        }
    }

    fn client_for(server: &MockGitHubServer) -> GitHubClient {
        let mut c = GitHubClient::new("tok", 5).unwrap();
        c.base_url = server.url();
        c
    }

    #[test]
    fn test_workflow_name() {
        assert_eq!(workflow_name(".github/workflows/n8n-ci.yml"), "n8n-ci.yml");
        assert_eq!(workflow_name("n8n-ci.yml"), "n8n-ci.yml");
    }

    #[test]
    fn test_repo_url_path() {
        assert_eq!(repo_url_path("owner/repo"), "owner/repo");
        assert_eq!(repo_url_path("my-org/my.repo"), "my-org/my.repo");
    }

    #[test]
    fn test_github_owner() {
        let server = MockGitHubServer::new(HashMap::from([(
            "/user".to_string(),
            (200, r#"{"login":"octocat"}"#.to_string()),
        )]));
        let c = client_for(&server);
        assert_eq!(github_owner(&c).unwrap(), "octocat");
    }

    #[test]
    fn test_github_owner_missing_login_errors() {
        let server = MockGitHubServer::new(HashMap::from([(
            "/user".to_string(),
            (200, r#"{}"#.to_string()),
        )]));
        let c = client_for(&server);
        assert!(github_owner(&c).is_err());
    }

    #[test]
    fn test_list_user_repos() {
        let server = MockGitHubServer::new(HashMap::from([(
            "/user/repos?per_page=100&sort=updated&affiliation=owner,collaborator,organization_member"
                .to_string(),
            (
                200,
                r#"[{"name":"repo1","full_name":"o/repo1"},{"name":"repo2"}]"#.to_string(),
            ),
        )]));
        let c = client_for(&server);
        let repos = list_user_repos(&c).unwrap();
        assert_eq!(repos.len(), 2);
    }

    #[test]
    fn test_list_repo_branches() {
        let server = MockGitHubServer::new(HashMap::from([(
            "/repos/owner/repo/branches?per_page=100".to_string(),
            (
                200,
                r#"[{"name":"main"},{"name":"dev"},{"name":"main"}]"#.to_string(),
            ),
        )]));
        let c = client_for(&server);
        let branches = list_repo_branches(&c, "owner/repo").unwrap();
        assert_eq!(branches, vec!["dev", "main"]);
    }

    #[test]
    fn test_list_workflow_runs() {
        let server = MockGitHubServer::new(HashMap::from([(
            "/repos/owner/repo/actions/workflows/ci.yml/runs?per_page=20".to_string(),
            (
                200,
                r#"{"workflow_runs":[{"id":1,"status":"completed"}]}"#.to_string(),
            ),
        )]));
        let c = client_for(&server);
        let runs = list_workflow_runs(&c, "owner/repo", "ci.yml").unwrap();
        assert_eq!(runs.len(), 1);
    }

    #[test]
    fn test_list_workflow_runs_missing_key_errors() {
        let server = MockGitHubServer::new(HashMap::from([(
            "/repos/owner/repo/actions/workflows/ci.yml/runs?per_page=20".to_string(),
            (200, r#"{}"#.to_string()),
        )]));
        let c = client_for(&server);
        assert!(list_workflow_runs(&c, "owner/repo", "ci.yml").is_err());
    }

    #[test]
    fn test_list_run_jobs() {
        let server = MockGitHubServer::new(HashMap::from([(
            "/repos/owner/repo/actions/runs/123/jobs?per_page=100".to_string(),
            (200, r#"{"jobs":[{"id":1,"name":"build"}]}"#.to_string()),
        )]));
        let c = client_for(&server);
        let jobs = list_run_jobs(&c, "owner/repo", "123").unwrap();
        assert_eq!(jobs.len(), 1);
    }

    #[test]
    fn test_fetch_job_logs() {
        let server = MockGitHubServer::new(HashMap::from([(
            "/repos/owner/repo/actions/jobs/1/logs".to_string(),
            (200, "line1\nline2\n".to_string()),
        )]));
        let c = client_for(&server);
        let logs = fetch_job_logs(&c, "owner/repo", "1").unwrap();
        assert!(logs.contains("line1"));
    }
}
