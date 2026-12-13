#![allow(unused)]

//! Support partagé pour les tests.
//!
//! Ce module centralise les mocks et helpers dupliqués dans plusieurs fichiers
//! de tests inline, afin d'éliminer la duplication de code (MockN8nServer,
//! parse_http_request, CapturedRequest, etc.).

pub mod test_fixtures;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

/// Requête HTTP capturée par un mock serveur.
#[derive(Clone, Debug)]
pub struct CapturedRequest {
    pub method: String,
    pub path: String,
    pub body: Option<serde_json::Value>,
    pub headers: HashMap<String, String>,
}

/// Faux serveur HTTP n8n (in-process).
///
/// Unifie les implémentations dupliquées dans :
/// - `n8n/api.rs` (MockN8nServer avec routes initiales)
/// - `workspaces/manager.rs` (MockN8nServer avec routes initiales)
/// - `workspaces/integration_harness.rs` (MockN8nServer avec set_route/get_requests)
/// - `workspaces/integration_tests.rs` (ré-export depuis integration_harness)
pub struct MockN8nServer {
    _thread: Option<thread::JoinHandle<()>>,
    _stop: Arc<std::sync::atomic::AtomicBool>,
    port: u16,
    routes: Arc<Mutex<HashMap<String, (u16, String)>>>,
    requests: Arc<Mutex<Vec<CapturedRequest>>>,
}

impl MockN8nServer {
    /// Crée un mock serveur sans routes initiales.
    pub fn new() -> std::io::Result<Self> {
        Self::new_with_routes(HashMap::new())
    }

    /// Crée un mock serveur avec une table de routes initiale (chemin -> corps JSON).
    /// Réponse 404 par défaut pour les chemins inconnus.
    pub fn new_with_routes(routes: HashMap<String, String>) -> std::io::Result<Self> {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        let port = listener.local_addr()?.port();
        listener.set_nonblocking(true)?;
        let routes = Arc::new(Mutex::new(
            routes
                .into_iter()
                .map(|(k, v)| (k, (200, v)))
                .collect(),
        ));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));

        let thread_routes = routes.clone();
        let thread_requests = requests.clone();
        let thread_stop = stop.clone();
        let thread = thread::spawn(move || {
            Self::run_listener(listener, thread_routes, thread_requests, thread_stop);
        });

        Ok(Self {
            _thread: Some(thread),
            _stop: stop,
            port,
            routes,
            requests,
        })
    }

    /// Constructeur pratique qui unwrape le `io::Result` (les tests ne gèrent pas
    /// l'échec de liaison de port).
    pub fn new_routes(routes: HashMap<String, String>) -> Self {
        Self::new_with_routes(routes).expect("impossible de lier le port du mock serveur n8n")
    }

    fn run_listener(
        listener: std::net::TcpListener,
        routes: Arc<Mutex<HashMap<String, (u16, String)>>>,
        requests: Arc<Mutex<Vec<CapturedRequest>>>,
        stop: Arc<std::sync::atomic::AtomicBool>,
    ) {
        loop {
            if stop.load(std::sync::atomic::Ordering::SeqCst) {
                break;
            }
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let routes = routes.clone();
                    let requests = requests.clone();
                    thread::spawn(move || {
                        let mut buf = [0u8; 8192];
                        let n = match stream.read(&mut buf) {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        let text = match std::str::from_utf8(&buf[..n]) {
                            Ok(t) => t,
                            Err(_) => return,
                        };
                        let (method, path, headers, body) = match parse_http_request(text) {
                            Some(v) => v,
                            None => return,
                        };
                        requests.lock().unwrap().push(CapturedRequest {
                            method: method.clone(),
                            path: path.clone(),
                            body: body.clone(),
                            headers: headers.clone(),
                        });
                        let (status, body) = {
                            let routes_lock = routes.lock().unwrap();
                            routes_lock
                                .get(&path)
                                .cloned()
                                .unwrap_or((404, r#"{"error":"not found"}"#.to_string()))
                        };
                        let resp = format!(
                            "HTTP/1.1 {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                            status,
                            body.len(),
                            body
                        );
                        let _ = stream.write_all(resp.as_bytes());
                    });
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(10));
                }
                Err(_) => break,
            }
        }
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn set_route(&self, path: &str, status: u16, body: &str) {
        self.routes
            .lock()
            .unwrap()
            .insert(path.to_string(), (status, body.to_string()));
    }

    pub fn get_requests(&self) -> Vec<CapturedRequest> {
        self.requests.lock().unwrap().clone()
    }

    pub fn clear_requests(&self) {
        self.requests.lock().unwrap().clear();
    }
}

impl Drop for MockN8nServer {
    fn drop(&mut self) {
        self._stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}

/// Parse une requête HTTP brute en ses composants.
pub fn parse_http_request(
    text: &str,
) -> Option<(
    String,
    String,
    HashMap<String, String>,
    Option<serde_json::Value>,
)> {
    let (head, body_str) = text.split_once("\r\n\r\n").unwrap_or((text, ""));
    let mut lines = head.lines();
    let request_line = lines.next()?;
    let parts: Vec<&str> = request_line.split_whitespace().collect();
    if parts.len() < 2 {
        return None;
    }
    let method = parts[0].to_string();
    let path = parts[1].to_string();
    let mut headers = HashMap::new();
    for line in lines {
        if let Some((k, v)) = line.split_once(": ") {
            headers.insert(k.to_string(), v.to_string());
        }
    }
    let body = if body_str.is_empty() {
        None
    } else {
        serde_json::from_str(body_str).ok()
    };
    Some((method, path, headers, body))
}

/// Serveur HTTP mock générique, facteur commun des serveurs de test
/// (`MockGitHubServer`, `BlockingMockServer`, …).
///
/// Écoute sur un port aléatoire de `127.0.0.1`, répond selon une table de
/// routes `chemin -> (statut, corps)` et renvoie `404` pour les inconnus.
pub struct MockHttpServer {
    _thread: Option<thread::JoinHandle<()>>,
    _stop: Arc<AtomicBool>,
    port: u16,
}

impl MockHttpServer {
    /// Crée un mock serveur avec une table de routes `chemin -> (statut, corps)`.
    pub fn new(routes: HashMap<String, (u16, String)>) -> Self {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        listener.set_nonblocking(true).unwrap();
        let routes = Arc::new(Mutex::new(routes));
        let stop = Arc::new(AtomicBool::new(false));

        let thread_routes = routes.clone();
        let thread_stop = stop.clone();
        let thread = thread::spawn(move || {
            loop {
                if thread_stop.load(std::sync::atomic::Ordering::SeqCst) {
                    break;
                }
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        let routes = thread_routes.clone();
                        thread::spawn(move || {
                            let mut buf = [0u8; 8192];
                            let _ = stream.read(&mut buf);
                            let path = std::str::from_utf8(&buf)
                                .ok()
                                .and_then(|s| s.lines().next())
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
                        thread::sleep(Duration::from_millis(10));
                    }
                    Err(_) => break,
                }
            }
        });

        Self {
            _thread: Some(thread),
            _stop: stop,
            port,
        }
    }

    /// Constructeur pratique à partir de `chemin -> corps` (tout en 200).
    pub fn new_routes(routes: HashMap<String, String>) -> Self {
        Self::new(
            routes
                .into_iter()
                .map(|(k, v)| (k, (200, v)))
                .collect(),
        )
    }

    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    pub fn port(&self) -> u16 {
        self.port
    }
}

impl Drop for MockHttpServer {
    fn drop(&mut self) {
        self._stop.store(true, std::sync::atomic::Ordering::SeqCst);
    }
}
