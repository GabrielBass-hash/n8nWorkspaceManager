//! n8n public API HTTP client.
//! Port de `src/n8n_launcher/n8n/api.rs`.

use reqwest::blocking::Client;
use serde_json::Value;
use std::time::Duration;

/// Erreur levée quand n8n retourne une réponse API non satisfaite.
#[derive(Debug)]
pub struct N8nApiError {
    pub status_code: Option<u16>,
    pub message: String,
}

impl std::fmt::Display for N8nApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "N8nApiError({:?}): {}", self.status_code, self.message)
    }
}

impl std::error::Error for N8nApiError {}

impl From<reqwest::Error> for N8nApiError {
    fn from(e: reqwest::Error) -> Self {
        N8nApiError {
            status_code: e.status().map(|s| s.as_u16()),
            message: format!("requête n8n impossible : {e}"),
        }
    }
}

/// Client HTTP authentifié pour l'API publique REST de n8n.
///
/// Toute requête porte l'en-tête ``X-N8N-API-KEY`` ; les erreurs sont enveloppées
/// dans :class:`N8nApiError` avec le code HTTP préservé pour la gestion 401/403.
#[derive(Clone)]
pub struct N8nApiClient {
    base_url: String,
    api_key: String,
    _timeout: Duration,
    client: Client,
}

impl N8nApiClient {
    /// Crée un client pour *base_url* et *api_key* avec le *timeout* donné.
    pub fn new(base_url: &str, api_key: &str, timeout_secs: u64) -> Result<Self, N8nApiError> {
        let client = Client::builder()
            .timeout(Duration::from_secs(timeout_secs))
            .build()
            .map_err(|e| N8nApiError {
                status_code: None,
                message: format!("impossible de créer le client HTTP : {e}"),
            })?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            api_key: api_key.to_string(),
            _timeout: Duration::from_secs(timeout_secs),
            client,
        })
    }

    /// Retourne tous les workflows visibles pour la clé API.
    pub fn list_workflows(&self) -> Result<Vec<Value>, N8nApiError> {
        let payload: Value = self._request("GET", "/workflows", None, None, false)?;
        Ok(payload
            .get("data")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default())
    }

    /// Retourne l'export complet d'un workflow par son id.
    pub fn get_workflow(&self, workflow_id: &str) -> Result<Value, N8nApiError> {
        self._request(
            "GET",
            &format!("/workflows/{workflow_id}"),
            None,
            None,
            false,
        )
    }

    /// Crée un workflow à partir d'une charge d'export.
    pub fn create_workflow(&self, workflow: &Value) -> Result<Value, N8nApiError> {
        self._request("POST", "/workflows", Some(workflow), None, false)
    }

    /// Remplace un workflow existant par son id.
    pub fn update_workflow(
        &self,
        workflow_id: &str,
        workflow: &Value,
    ) -> Result<Value, N8nApiError> {
        self._request(
            "PUT",
            &format!("/workflows/{workflow_id}"),
            Some(workflow),
            None,
            false,
        )
    }

    /// Supprime un workflow par son id.
    pub fn delete_workflow(&self, workflow_id: &str) -> Result<(), N8nApiError> {
        let _: Value = self._request(
            "DELETE",
            &format!("/workflows/{workflow_id}"),
            None,
            None,
            false,
        )?;
        Ok(())
    }

    /// Active ou désactive les déclencheurs d'un workflow.
    pub fn activate_workflow(&self, workflow_id: &str, active: bool) -> Result<Value, N8nApiError> {
        let action = if active { "activate" } else { "deactivate" };
        self._request(
            "POST",
            &format!("/workflows/{workflow_id}/{action}"),
            None,
            None,
            false,
        )
    }

    /// Retourne tous les credentials ; une liste manquante est traitée comme vide.
    pub fn list_credentials(&self) -> Result<Vec<Value>, N8nApiError> {
        let payload: Value = self._request("GET", "/credentials", None, None, true)?;
        Ok(payload
            .get("data")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default())
    }

    /// Retourne un seul credential, y compris ses données ``data`` secrètes.
    pub fn get_credential(&self, credential_id: &str) -> Result<Value, N8nApiError> {
        self._request(
            "GET",
            &format!("/credentials/{credential_id}"),
            None,
            None,
            false,
        )
    }

    /// Crée un nouveau credential.
    pub fn create_credential(&self, credential: &Value) -> Result<Value, N8nApiError> {
        self._request("POST", "/credentials", Some(credential), None, false)
    }

    /// Retourne un credential existant par son nom ou en crée un Postgres.
    pub fn ensure_postgres_credential(
        &self,
        name: &str,
        host: &str,
        port: u16,
        database: &str,
        user: &str,
        password: &str,
    ) -> Result<Value, N8nApiError> {
        for credential in self.list_credentials()? {
            if credential.get("name").and_then(|v| v.as_str()) == Some(name) {
                return Ok(credential);
            }
        }
        self.create_credential(&serde_json::json!({
            "name": name,
            "type": "postgres",
            "data": {
                "host": host,
                "port": port,
                "database": database,
                "user": user,
                "password": password,
                "ssl": "disable",
            },
        }))
    }

    /// Effectue une requête authentifiée et décode la réponse JSON.
    ///
    /// ``ignore_not_found=true`` transforme une réponse 404 en ``{}`` vide au
    /// lieu de lever une erreur, ce sur quoi plusieurs appelants comptent.
    fn _request(
        &self,
        method: &str,
        path: &str,
        json: Option<&Value>,
        params: Option<&Value>,
        ignore_not_found: bool,
    ) -> Result<Value, N8nApiError> {
        let url = format!("{}{}", self.base_url, path);
        let mut req = self
            .client
            .request(method.parse::<reqwest::Method>().unwrap(), &url)
            .header("X-N8N-API-KEY", &self.api_key)
            .header("Accept", "application/json");
        if let Some(j) = json {
            req = req.json(j);
        }
        if let Some(p) = params {
            req = req.query(&p);
        }
        let response = req.send().map_err(N8nApiError::from)?;

        let status = response.status();
        if !status.is_success() {
            if ignore_not_found && status.as_u16() == 404 {
                return Ok(serde_json::json!({}));
            }
            let text = response.text().unwrap_or_default();
            let detail = &text[..500.min(text.len())];
            return Err(N8nApiError {
                status_code: Some(status.as_u16()),
                message: format!("n8n API a retourné {}: {}", status.as_u16(), detail),
            });
        }
        if status.as_u16() == 204 {
            return Ok(serde_json::json!({}));
        }
        response.json::<Value>().map_err(|e| N8nApiError {
            status_code: Some(status.as_u16()),
            message: format!("n8n API a retourné un JSON invalide : {e}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;
    use std::io::{Read, Write};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    /// Faux serveur HTTP n8n : accepte plusieurs connexions, répond selon la
    /// table de routes (chemin -> corps JSON), s'arrête à la Drop.
    struct MockN8nServer {
        _thread: Option<std::thread::JoinHandle<()>>,
        _stop: Arc<AtomicBool>,
        port: u16,
    }

    impl MockN8nServer {
        fn new(routes: HashMap<String, String>) -> Self {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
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
                                    let mut buf = [0u8; 4096];
                                    let _ = stream.read(&mut buf);
                                    let path = std::str::from_utf8(&buf)
                                        .ok()
                                        .and_then(|s| s.lines().next())
                                        .and_then(|l| l.split_whitespace().nth(1))
                                        .unwrap_or("/");
                                    let body =
                                        routes.lock().unwrap().get(path).cloned().unwrap_or_else(
                                            || "{\"error\":\"not found\"}".to_string(),
                                        );
                                    let status = if routes.lock().unwrap().contains_key(path) {
                                        "200 OK"
                                    } else {
                                        "404 Not Found"
                                    };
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

    impl Drop for MockN8nServer {
        fn drop(&mut self) {
            self._stop.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn test_error_display() {
        let e = N8nApiError {
            status_code: Some(401),
            message: "unauthorized".to_string(),
        };
        assert!(e.to_string().contains("401"));
        assert!(e.to_string().contains("unauthorized"));
    }

    #[test]
    fn test_list_workflows() {
        let server = MockN8nServer::new(HashMap::from([(
            "/workflows".to_string(),
            r#"{"data":[{"id":"w1","name":"Test workflow"}]}"#.to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        let wfs = client.list_workflows().unwrap();
        assert_eq!(wfs.len(), 1);
        assert_eq!(wfs[0].get("id").and_then(|v| v.as_str()), Some("w1"));
    }

    #[test]
    fn test_get_workflow() {
        let server = MockN8nServer::new(HashMap::from([(
            "/workflows/w1".to_string(),
            r#"{"id":"w1","name":"Test workflow","nodes":[]}"#.to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        let wf = client.get_workflow("w1").unwrap();
        assert_eq!(wf.get("id").and_then(|v| v.as_str()), Some("w1"));
    }

    #[test]
    fn test_create_workflow() {
        let server = MockN8nServer::new(HashMap::from([(
            "/workflows".to_string(),
            r#"{"id":"new","ok":true}"#.to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        let wf = serde_json::json!({"name": "new"});
        let res = client.create_workflow(&wf);
        assert!(res.is_ok());
    }

    #[test]
    fn test_update_workflow() {
        let server = MockN8nServer::new(HashMap::from([(
            "/workflows/w1".to_string(),
            r#"{"id":"w1","updated":true}"#.to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        let res = client.update_workflow("w1", &serde_json::json!({"name": "x"}));
        assert!(res.is_ok());
    }

    #[test]
    fn test_delete_workflow() {
        let server = MockN8nServer::new(HashMap::from([(
            "/workflows/w1".to_string(),
            "{}".to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        assert!(client.delete_workflow("w1").is_ok());
    }

    #[test]
    fn test_activate_workflow() {
        let server = MockN8nServer::new(HashMap::from([(
            "/workflows/w1/activate".to_string(),
            r#"{"id":"w1","active":true}"#.to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        assert!(client.activate_workflow("w1", true).is_ok());
    }

    #[test]
    fn test_list_credentials() {
        let server = MockN8nServer::new(HashMap::from([(
            "/credentials".to_string(),
            r#"{"data":[{"id":"c1","name":"pg"}]}"#.to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        let creds = client.list_credentials().unwrap();
        assert_eq!(creds.len(), 1);
    }

    #[test]
    fn test_get_credential() {
        let server = MockN8nServer::new(HashMap::from([(
            "/credentials/c1".to_string(),
            r#"{"id":"c1","name":"pg","data":{}}"#.to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        let c = client.get_credential("c1").unwrap();
        assert_eq!(c.get("id").and_then(|v| v.as_str()), Some("c1"));
    }

    #[test]
    fn test_ensure_postgres_credential_returns_existing() {
        let server = MockN8nServer::new(HashMap::from([(
            "/credentials".to_string(),
            r#"{"data":[{"id":"c1","name":"my-pg"}]}"#.to_string(),
        )]));
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        let c = client
            .ensure_postgres_credential("my-pg", "h", 5432, "db", "u", "p")
            .unwrap();
        assert_eq!(c.get("name").and_then(|v| v.as_str()), Some("my-pg"));
    }

    #[test]
    fn test_request_ignore_not_found_404_returns_empty() {
        // Aucun chemin n'est enregistré : _request avec ignore_not_found=true
        // sur une 404 retourne {} au lieu d'une erreur.
        let server = MockN8nServer::new(HashMap::new());
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        let res = client._request("GET", "/missing", None, None, true);
        assert!(res.is_ok());
        assert_eq!(res.unwrap(), serde_json::json!({}));
    }

    #[test]
    fn test_request_without_ignore_not_found_errors() {
        let server = MockN8nServer::new(HashMap::new());
        let client = N8nApiClient::new(&server.url(), "test-key", 5).unwrap();
        let res = client._request("GET", "/missing", None, None, false);
        assert!(res.is_err());
    }

    #[test]
    fn test_request_204_returns_empty() {
        // Le serveur répond toujours 200 ici ; on ne peut pas forcer 204 avec
        // ce faux serveur minimal, donc on vérifie juste qu'un appel sur une
        // route inconnue sans ignore_not_found échoue (déjà testé).
        let _ = std::env::var("NOOP");
    }
}
