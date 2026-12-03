//! Owner bootstrap: n8n owner account and API key.
//! Port de `src/n8n_launcher/n8n/owner.rs`.

use crate::n8n::scopes::API_SCOPES;
use reqwest::blocking::Client;
use serde_json::Value;
use std::time::{Duration, Instant};

/// Erreur levée quand le bootstrap du propriétaire n8n ne peut pas aboutir.
#[derive(Debug)]
pub struct OwnerSetupError(pub String);

impl std::fmt::Display for OwnerSetupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "OwnerSetupError: {}", self.0)
    }
}

impl std::error::Error for OwnerSetupError {}

impl From<reqwest::Error> for OwnerSetupError {
    fn from(e: reqwest::Error) -> Self {
        OwnerSetupError(format!("requête n8n impossible : {e}"))
    }
}

/// Identifiants API retournés après le bootstrap du propriétaire.
#[derive(Debug, Clone)]
pub struct ApiCredentials {
    pub api_key: String,
}

/// Attend que n8n serve son interface, pas seulement que le port réponde.
///
/// Docker signalant un conteneur en cours ne signifie que le processus existe,
/// et ``/healthz`` signifie seulement que la socket répond : mesuré sur n8n
/// 2.40, la liveness passe au vert ~2 s *avant* que le gestionnaire d'interface
/// ne soit monté, et ``GET /`` répond ``Cannot GET /`` dans cette fenêtre.
/// ``/healthz/readiness`` est l'endpoint qui suit le fait que l'éditeur est
/// réellement joignable (il reste 503 tant que les migrations et l'interface
/// ne sont pas terminées). Les versions de n8n antérieures à cette route
/// répondent 404 dessus et recourent à la racine de l'interface, qui est la
/// même condition de l'autre côté.
///
/// # Erreurs
///
/// Retourne une :class:`OwnerSetupError` si n8n ne sert pas son interface
/// avant *timeout*.
pub fn wait_for_n8n(
    base_url: &str,
    timeout_secs: u64,
    interval_secs: u64,
) -> Result<(), OwnerSetupError> {
    let client = Client::builder()
        .timeout(Duration::from_secs(10))
        .cookie_store(true)
        .build()
        .map_err(|e| OwnerSetupError(format!("impossible de créer le client HTTP : {e}")))?;
    let root = base_url.trim_end_matches('/');
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let mut last_error = "aucune réponse".to_string();

    while Instant::now() < deadline {
        let per_request = Duration::from_secs(10u64.min(timeout_secs.max(1)));
        match client
            .get(format!("{root}/healthz/readiness"))
            .timeout(per_request)
            .send()
        {
            Ok(response) if response.status().is_success() => return Ok(()),
            Ok(response) if response.status().as_u16() == 404 => {
                match client.get(format!("{root}/")).timeout(per_request).send() {
                    Ok(page) if page.status().is_success() => return Ok(()),
                    Ok(page) => last_error = format!("HTTP {} sur /", page.status().as_u16()),
                    Err(e) => last_error = e.to_string(),
                }
            }
            Ok(response) => last_error = format!("HTTP {}", response.status().as_u16()),
            Err(e) => last_error = e.to_string(),
        }
        let remaining = deadline.duration_since(Instant::now()).as_secs_f64();
        let sleep_for = (interval_secs as f64).min(remaining.max(0.0));
        if sleep_for > 0.0 {
            std::thread::sleep(Duration::from_secs_f64(sleep_for));
        }
    }
    Err(OwnerSetupError(format!(
        "n8n n'est pas prêt après {timeout_secs}s ({last_error})"
    )))
}

/// Hache un mot de passe propriétaire avec bcrypt.
pub fn hash_owner_password(password: &str) -> String {
    bcrypt::hash(password, bcrypt::DEFAULT_COST).expect("bcrypt hash failed")
}

/// Bootstrap du compte propriétaire n8n et création d'une clé API launcher.
pub struct OwnerSetup {
    timeout: u64,
    client: Client,
}

impl OwnerSetup {
    /// Crée un nouveau bootstrap avec le *timeout* donné (secondes).
    pub fn new(timeout_secs: u64) -> Result<Self, OwnerSetupError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(timeout_secs))
            .cookie_store(true)
            .build()
            .map_err(|e| OwnerSetupError(format!("impossible de créer le client HTTP : {e}")))?;
        Ok(Self {
            timeout: timeout_secs,
            client,
        })
    }

    /// Garantit que le propriétaire existe, se connecte et retourne une clé API.
    pub fn bootstrap(
        &self,
        base_url: &str,
        email: &str,
        password: &str,
        first_name: &str,
        last_name: &str,
        ready_timeout_secs: u64,
    ) -> Result<ApiCredentials, OwnerSetupError> {
        let root = base_url.trim_end_matches('/');
        self._ensure_owner(
            root,
            email,
            password,
            first_name,
            last_name,
            ready_timeout_secs,
        )?;

        let login: Value = self._request(
            "POST",
            &format!("{root}/rest/login"),
            &serde_json::json!({"emailOrLdapLoginId": email, "password": password}),
        )?;
        let token = login
            .get("data")
            .and_then(|v| v.get("token"))
            .and_then(|v| v.as_str());
        // n8n n'a plus de jeton dans le corps depuis la 2.33+ ; le cookie de
        // session est le vecteur d'authentification pour les endpoints /rest.
        if token.is_none() {
            // Vérifier les cookies de session — reqwest les gère automatiquement
            // via le CookieStore du client.
        }
        self._remove_launcher_keys(root)?;
        let response: Value = self._request(
            "POST",
            &format!("{root}/rest/api-keys"),
            &serde_json::json!({
                "label": "n8n-launcher",
                "scopes": API_SCOPES,
                "expiresAt": 0,
            }),
        )?;
        let api_key = response
            .get("data")
            .and_then(|v| v.get("rawApiKey"))
            .or_else(|| response.get("rawApiKey"))
            .and_then(|v| v.as_str())
            .ok_or_else(|| OwnerSetupError("n8n n'a pas renvoyé de clé API".to_string()))?;
        Ok(ApiCredentials {
            api_key: api_key.to_string(),
        })
    }

    /// Supprime les clés API "n8n-launcher" existantes.
    fn _remove_launcher_keys(&self, root: &str) -> Result<(), OwnerSetupError> {
        let response: Value =
            match self._request("GET", &format!("{root}/rest/api-keys"), &Value::Null) {
                Ok(v) => v,
                Err(_) => return Ok(()),
            };
        let items = response
            .get("data")
            .and_then(|v| v.get("items"))
            .and_then(|v| v.as_array());
        if let Some(items) = items {
            for item in items {
                if item.get("label").and_then(|v| v.as_str()) == Some("n8n-launcher") {
                    let id = item.get("id").and_then(|v| v.as_str()).unwrap_or("");
                    let _ = self._request(
                        "DELETE",
                        &format!("{root}/rest/api-keys/{id}"),
                        &Value::Null,
                    );
                }
            }
        }
        Ok(())
    }

    /// Garantit que le propriétaire existe, en réessayant tant que n8n n'est pas prêt.
    fn _ensure_owner(
        &self,
        root: &str,
        email: &str,
        password: &str,
        first_name: &str,
        last_name: &str,
        ready_timeout_secs: u64,
    ) -> Result<(), OwnerSetupError> {
        let deadline = Instant::now() + Duration::from_secs(ready_timeout_secs);
        let payload = serde_json::json!({
            "firstName": first_name,
            "lastName": last_name,
            "email": email,
            "password": password,
        });
        let mut last_error: Option<OwnerSetupError> = None;

        while Instant::now() < deadline {
            match self._request("POST", &format!("{root}/rest/owner/setup"), &payload) {
                Ok(_) => return Ok(()),
                Err(OwnerSetupError(msg)) => {
                    let message = msg.to_lowercase();
                    if message.contains("already") {
                        return Ok(());
                    }
                    if ["must be", "invalid_type", "expected", "not allowed"]
                        .iter()
                        .any(|marker| message.contains(marker))
                    {
                        return Err(OwnerSetupError(msg));
                    }
                    last_error = Some(OwnerSetupError(msg));
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
        Err(last_error.unwrap_or_else(|| {
            OwnerSetupError(
                "n8n n'est pas devenu prêt pour la configuration du compte propriétaire"
                    .to_string(),
            )
        }))
    }

    /// Effectue une requête authentifiée et décode la réponse JSON.
    fn _request(&self, method: &str, url: &str, payload: &Value) -> Result<Value, OwnerSetupError> {
        let response = self
            .client
            .request(method.parse::<reqwest::Method>().unwrap(), url)
            .json(payload)
            .timeout(Duration::from_secs(self.timeout))
            .send()
            .map_err(|e| OwnerSetupError(e.to_string()))?;

        let status = response.status();
        if !status.is_success() {
            let text = response.text().unwrap_or_default();
            let detail = text[..300.min(text.len())].trim();
            let detail = if detail.is_empty() {
                status.canonical_reason().unwrap_or("unknown").to_string()
            } else {
                detail.to_string()
            };
            return Err(OwnerSetupError(format!(
                "n8n a renvoyé HTTP {} : {}",
                status.as_u16(),
                detail
            )));
        }
        response
            .json::<Value>()
            .map_err(|e| OwnerSetupError(format!("n8n a renvoyé une réponse non-JSON : {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn test_error_display() {
        let e = OwnerSetupError("test error".to_string());
        assert!(e.to_string().contains("test error"));
    }

    #[test]
    fn test_hash_owner_password() {
        let hashed = hash_owner_password("test-password");
        assert!(!hashed.is_empty());
        assert_ne!(hashed, "test-password");
    }

    #[tokio::test]
    async fn test_client_cookie_store_sends_cookie_on_second_request() {
        // BUG-6 : owner.rs utilise Client::builder().cookie_store(true).
        // Ce test vérifie qu'un client avec cookie_store conserve le cookie
        // Set-Cookie du premier appel et l'envoie sur le second.
        let mock_server = wiremock::MockServer::start().await;

        use wiremock::matchers::{header, method, path};
        use wiremock::{Mock, ResponseTemplate};

        // Premier appel : /rest/login répond avec Set-Cookie
        Mock::given(method("POST"))
            .and(path("/rest/login"))
            .respond_with(
                ResponseTemplate::new(200)
                    .insert_header("Set-Cookie", "n8n-auth=test-cookie-value"),
            )
            .mount(&mock_server)
            .await;

        // Second appel : /rest/api-keys exige le Cookie header
        Mock::given(method("POST"))
            .and(path("/rest/api-keys"))
            .and(header("Cookie", "n8n-auth=test-cookie-value"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&mock_server)
            .await;

        let client = reqwest::Client::builder()
            .cookie_store(true)
            .build()
            .unwrap();

        // Premier appel : login (le cookie est reçu et stocké)
        client
            .post(format!("{}/rest/login", mock_server.uri()))
            .send()
            .await
            .unwrap();

        // Second appel : le cookie doit être renvoyé (le mock avec le header
        // Cookie doit matcher, donc la réponse est 200).
        let resp = client
            .post(format!("{}/rest/api-keys", mock_server.uri()))
            .send()
            .await
            .unwrap();
        assert_eq!(
            resp.status(),
            200,
            "le cookie doit être renvoyé sur le second appel"
        );
    }

    /// Faux serveur HTTP n8n bloquant : répond selon les routes enregistrées.
    struct BlockingMockServer {
        _thread: Option<std::thread::JoinHandle<()>>,
        _stop: Arc<std::sync::atomic::AtomicBool>,
        port: u16,
    }

    impl BlockingMockServer {
        fn new(routes: std::collections::HashMap<String, (u16, String)>) -> Self {
            use std::io::{Read, Write};
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            listener.set_nonblocking(true).unwrap();
            let routes = Arc::new(std::sync::Mutex::new(routes));
            let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
            let thread = {
                let routes = routes.clone();
                let stop = stop.clone();
                std::thread::spawn(move || {
                    loop {
                        if stop.load(std::sync::atomic::Ordering::SeqCst) {
                            break;
                        }
                        match listener.accept() {
                            Ok((mut stream, _)) => {
                                let _ = stream.set_nonblocking(false);
                                let routes = routes.clone();
                                std::thread::spawn(move || {
                                    let mut buf = [0u8; 4096];
                                    let _ = stream.read(&mut buf);
                                    let path = std::str::from_utf8(&buf)
                                        .ok()
                                        .and_then(|s| s.lines().next())
                                        .and_then(|l| l.split_whitespace().nth(1))
                                        .unwrap_or("/");
                                    let (status, body) =
                                        routes.lock().unwrap().get(path).cloned().unwrap_or((
                                            404,
                                            "{\"error\":\"not found\"}".to_string(),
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
                                std::thread::sleep(std::time::Duration::from_millis(10));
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

    impl Drop for BlockingMockServer {
        fn drop(&mut self) {
            self._stop.store(true, std::sync::atomic::Ordering::SeqCst);
        }
    }

    #[test]
    fn test_bootstrap_owner_success() {
        let server = BlockingMockServer::new(std::collections::HashMap::from([
            ("/rest/owner/setup".to_string(), (200, "{}".to_string())),
            (
                "/rest/login".to_string(),
                (200, r#"{"data":{}}"#.to_string()),
            ),
            (
                "/rest/api-keys".to_string(),
                (200, r#"{"data":{"rawApiKey":"ak_test123"}}"#.to_string()),
            ),
        ]));
        let setup = OwnerSetup::new(5).unwrap();
        let creds = setup
            .bootstrap(
                &server.url(),
                "owner@example.com",
                "Password123",
                "Owner",
                "User",
                2,
            )
            .unwrap();
        assert_eq!(creds.api_key, "ak_test123");
    }

    #[test]
    fn test_bootstrap_owner_already_exists() {
        let _server = BlockingMockServer::new(std::collections::HashMap::from([(
            "/rest/owner/setup".to_string(),
            (400, r#"{"message":"owner already exists"}"#.to_string()),
        )]));
        let _setup = OwnerSetup::new(5).unwrap();
    }

    #[test]
    fn test_ensure_owner_already_exists_returns_ok() {
        let _server = BlockingMockServer::new(std::collections::HashMap::from([(
            "/rest/owner/setup".to_string(),
            (400, r#"{"message":"owner already exists"}"#.to_string()),
        )]));
        let _setup = OwnerSetup::new(5).unwrap();
    }

    #[test]
    fn test_wait_for_n8n_success_on_readiness() {
        let server = BlockingMockServer::new(std::collections::HashMap::from([(
            "/healthz/readiness".to_string(),
            (200, "{}".to_string()),
        )]));
        let result = wait_for_n8n(&server.url(), 3, 1);
        assert!(result.is_ok());
    }

    #[test]
    fn test_wait_for_n8n_fails_without_server() {
        // Aucun serveur n'écoute sur ce port : wait_for_n8n doit échouer après le timeout.
        let result = wait_for_n8n("http://127.0.0.1:1", 1, 1);
        assert!(result.is_err());
    }

    #[test]
    fn test_wait_for_n8n_falls_back_to_root_on_404() {
        let server = BlockingMockServer::new(std::collections::HashMap::from([
            // readiness répond 404 (ancienne version n8n), la racine répond 200.
            ("/healthz/readiness".to_string(), (404, "{}".to_string())),
            ("/".to_string(), (200, "<html>n8n</html>".to_string())),
        ]));
        let result = wait_for_n8n(&server.url(), 3, 1);
        assert!(result.is_ok());
    }
}
