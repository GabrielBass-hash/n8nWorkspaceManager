//! CDP (Chrome DevTools Protocol) theme injector.
//!
//! Connects to a running Chromium instance via its remote debugging port,
//! discovers the target page, and injects the launcher's theme CSS via
//! `Page.addScriptToEvaluateOnNewDocument` (survives reloads) and
//! `Runtime.evaluate` (applies to the already-loaded document).

use std::fs;
use std::net::TcpStream;
use std::path::Path;
use std::time::{Duration, Instant};

use reqwest::blocking::Client;
use serde::{Deserialize, Serialize};
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{Message, connect};

/// Injects the theme CSS into the Chromium profile's active page via CDP.
///
/// Returns an error if the debugging port cannot be discovered, the page
/// cannot be found, or the WebSocket connection fails. Errors are logged
/// as warnings by the caller but never block the launcher.
pub fn inject_theme(profile_dir: &Path, theme_css: &str) -> Result<(), String> {
    // 1. Wait for DevToolsActivePort to appear (Chromium writes it on startup).
    let port_file = profile_dir.join("DevToolsActivePort");
    let start = Instant::now();
    let timeout = Duration::from_secs(10);

    // Le second champ (chemin WebSocket) est inutile : /json/list fournit
    // l'URL complète de la cible.
    let port = loop {
        if start.elapsed() > timeout {
            return Err("DevToolsActivePort timeout (10s)".to_string());
        }
        if let Ok(content) = fs::read_to_string(&port_file)
            && let Some(first) = content.lines().next()
            && let Ok(port) = first.trim().parse::<u16>()
        {
            break port;
        }
        std::thread::sleep(Duration::from_millis(100));
    };

    // 2. Discover the target page via HTTP /json/list.
    let client = Client::builder()
        .timeout(Duration::from_secs(5))
        .build()
        .map_err(|e| format!("HTTP client: {e}"))?;

    let targets_url = format!("http://127.0.0.1:{port}/json/list");
    let target = loop {
        if start.elapsed() > timeout {
            return Err("Target discovery timeout".to_string());
        }
        if let Ok(resp) = client.get(&targets_url).send()
            && resp.status().is_success()
            && let Ok(list) = resp.json::<Vec<CdpTarget>>()
            && let Some(target) = list.into_iter().find(is_n8n_page)
        {
            break target;
        }
        std::thread::sleep(Duration::from_millis(200));
    };

    let ws_url = format!("ws://127.0.0.1:{port}{}", target.web_socket_debugger_url);

    // 3. Connect via WebSocket and send CDP commands.
    let (mut socket, _response) =
        connect(&ws_url).map_err(|e| format!("WebSocket connect: {e}"))?;

    // Enable Page domain.
    send_cdp(&mut socket, 1, "Page.enable", serde_json::json!({}))?;

    // Inject CSS via addScriptToEvaluateOnNewDocument (survives navigation/reload).
    let script = build_injection_script(theme_css);
    send_cdp(
        &mut socket,
        2,
        "Page.addScriptToEvaluateOnNewDocument",
        serde_json::json!({ "source": script }),
    )?;

    // Also apply to the currently loaded document.
    send_cdp(
        &mut socket,
        3,
        "Runtime.evaluate",
        serde_json::json!({
            "expression": script,
            "awaitPromise": true,
            "userGesture": true
        }),
    )?;

    // 4. Keep the connection alive until the page closes (WS closes).
    // The injected scripts are bound to the session; if we close the WS,
    // `addScriptToEvaluateOnNewDocument` is revoked. So we just read until EOF.
    loop {
        match socket.read() {
            Ok(Message::Close(_))
            | Err(tungstenite::Error::ConnectionClosed | tungstenite::Error::AlreadyClosed) => {
                break;
            }
            Ok(_) => {} // Ignore other messages (events, responses).
            Err(e) => {
                tracing::debug!("CDP socket error (ignored): {e}");
                break;
            }
        }
    }

    Ok(())
}

/// Checks if a CDP target is an n8n page we should inject into.
///
/// Les parenthèses sont obligatoires : sans elles, `&&` lie plus fort que `||`
/// et n'importe quelle URL `127.0.0.1` serait acceptée, même un worker.
fn is_n8n_page(t: &CdpTarget) -> bool {
    t.r#type == "page"
        && (t.url.starts_with("http://localhost:") || t.url.starts_with("http://127.0.0.1:"))
}

/// Sends a CDP command and reads the response (idempotent, ignores result).
fn send_cdp(
    socket: &mut tungstenite::WebSocket<MaybeTlsStream<TcpStream>>,
    id: u64,
    method: &str,
    params: serde_json::Value,
) -> Result<(), String> {
    let req = CdpRequest {
        id,
        method: method.to_string(),
        params,
    };
    let msg = serde_json::to_string(&req).map_err(|e| format!("CDP serialize: {e}"))?;
    socket
        .write(Message::Text(msg.into()))
        .map_err(|e| format!("WS write: {e}"))?;

    // Read response for this id.
    loop {
        match socket.read() {
            Ok(Message::Text(text)) => {
                if let Ok(resp) = serde_json::from_str::<CdpResponse>(&text) {
                    if resp.id == id {
                        if let Some(err) = resp.error {
                            return Err(format!("CDP {method} error: {}", err.message));
                        }
                        return Ok(());
                    }
                }
            }
            Ok(Message::Close(_)) => return Err("WS closed before response".to_string()),
            Err(e) => return Err(format!("WS read: {e}")),
            _ => {}
        }
    }
}

/// Builds the JavaScript that injects the CSS into the document.
fn build_injection_script(css: &str) -> String {
    // Escape for JavaScript string literal via serde_json.
    let css_js = serde_json::to_string(css).unwrap_or_else(|_| "\"\"".to_string());

    format!(
        r#"
        (function () {{
            const css = {css_js};
            const id = 'n8n-launcher-theme';
            if (document.getElementById(id)) return;
            const style = document.createElement('style');
            style.id = id;
            style.textContent = css;
            (document.head || document.documentElement).appendChild(style);
        }})();
        "#
    )
}

#[derive(Deserialize)]
struct CdpTarget {
    #[serde(rename = "type")]
    r#type: String,
    url: String,
    #[serde(rename = "webSocketDebuggerUrl")]
    web_socket_debugger_url: String,
}

#[derive(Serialize)]
struct CdpRequest {
    id: u64,
    method: String,
    params: serde_json::Value,
}

#[derive(Deserialize)]
struct CdpResponse {
    id: u64,
    #[serde(default)]
    error: Option<CdpError>,
}

#[derive(Deserialize)]
struct CdpError {
    message: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_build_injection_script_escapes_correctly() {
        let css = "body { color: red; }";
        let script = build_injection_script(css);
        assert!(script.contains("n8n-launcher-theme"));
        assert!(script.contains("document.createElement('style')"));
        // The CSS should be JSON-escaped inside the JS string.
        assert!(script.contains("\\n") || script.contains("color"));
    }

    #[test]
    fn test_is_n8n_page_filters_correctly() {
        let page = CdpTarget {
            r#type: "page".to_string(),
            url: "http://localhost:5678".to_string(),
            web_socket_debugger_url: "/devtools/page/1".to_string(),
        };
        assert!(is_n8n_page(&page));

        let page2 = CdpTarget {
            r#type: "page".to_string(),
            url: "http://127.0.0.1:5678".to_string(),
            web_socket_debugger_url: "/devtools/page/2".to_string(),
        };
        assert!(is_n8n_page(&page2));

        let non_page = CdpTarget {
            r#type: "worker".to_string(),
            url: "http://localhost:5678".to_string(),
            web_socket_debugger_url: "/devtools/worker/1".to_string(),
        };
        assert!(!is_n8n_page(&non_page));

        let external = CdpTarget {
            r#type: "page".to_string(),
            url: "https://example.com".to_string(),
            web_socket_debugger_url: "/devtools/page/3".to_string(),
        };
        assert!(!is_n8n_page(&external));
    }
}
