//! Cycle de vie : arrêt ordonné, signaux, durée de session, disponibilité GUI.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use crate::core::config::ConfigStore;
use crate::core::models::WorkspaceState;
use crate::docker::manager::DockerManager;
use crate::monitoring::events::Event;
use crate::monitoring::store::EventStore;
use crate::workspaces::close::CloseSequence;
use crate::workspaces::manager::WorkspaceManager;

static SHUTDOWN: std::sync::OnceLock<AtomicBool> = std::sync::OnceLock::new();

fn shutdown_flag() -> &'static AtomicBool {
    SHUTDOWN.get_or_init(|| AtomicBool::new(false))
}

/// Demande à l'app iced de quitter.
pub fn request_shutdown() -> bool {
    shutdown_flag().store(true, Ordering::SeqCst);
    true
}

/// Vrai une fois `request_shutdown` appelé.
pub fn shutdown_requested() -> bool {
    shutdown_flag().load(Ordering::SeqCst)
}

/// Oublie la demande (tests / redémarrage).
pub fn clear_shutdown() {
    shutdown_flag().store(false, Ordering::SeqCst)
}

/// Un affichage est-il disponible ?
pub fn display_available() -> bool {
    if cfg!(target_os = "linux") {
        std::env::var("DISPLAY").is_ok() || std::env::var("WAYLAND_DISPLAY").is_ok()
    } else {
        true
    }
}

/// Le shell ne peut pas s'afficher.
#[derive(Debug)]
pub struct GuiUnavailable(pub String);

impl std::fmt::Display for GuiUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "GuiUnavailable: {}", self.0)
    }
}

impl std::error::Error for GuiUnavailable {}

/// Iced crée son Application à chaque `run()`.
pub fn ensure_application() {}

/// Durée de session au format h:mm:ss (sans f64).
pub fn session_length(started: Instant) -> String {
    let seconds = started.elapsed().as_secs();
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
}

/// Best-effort : arrête tous les workspaces via la séquence de fermeture
/// ordonnée (export → sync git → arrêt), hooks pilotés par le manager.
pub fn stop_all(store: &ConfigStore, docker: &DockerManager) {
    let manager = WorkspaceManager::new(store, docker);
    let hooks = manager.close_hooks();
    let _ = CloseSequence::new(&manager, hooks).run();
}

/// Ferme proprement la session : arrêt de chaque workspace, trace, reset du
/// drapeau d'arrêt.
pub fn close_session(
    store: &ConfigStore,
    docker: &DockerManager,
    started: Instant,
    monitor: Option<&EventStore>,
) -> anyhow::Result<()> {
    let running = store
        .load()
        .map(|c| {
            c.workspaces
                .iter()
                .filter(|w| w.state != WorkspaceState::STOPPED)
                .count()
        })
        .unwrap_or(0);
    let manager = WorkspaceManager::new(store, docker);
    let hooks = manager.close_hooks();
    let _ = CloseSequence::new(&manager, hooks).run();
    let message = format!(
        "Surveillance terminée — session de {}, {} workspace(s) en cours à la fermeture",
        session_length(started),
        running
    );
    tracing::info!("{message}");
    if let Some(monitor) = monitor {
        let _ = monitor.append(&Event::new(
            "session.end".to_string(),
            "INFO".to_string(),
            message,
        ));
    }
    clear_shutdown();
    Ok(())
}

/// Handlers de signaux pour un arrêt gracieux.
pub fn install_signal_handlers(store: &ConfigStore, docker: &DockerManager) {
    static STORE: std::sync::OnceLock<Arc<ConfigStore>> = std::sync::OnceLock::new();
    static DOCKER: std::sync::OnceLock<Arc<DockerManager>> = std::sync::OnceLock::new();
    let _ = STORE.set(Arc::new(store.clone()));
    let _ = DOCKER.set(Arc::new(docker.clone()));
    if let (Some(store), Some(docker)) = (STORE.get().cloned(), DOCKER.get().cloned()) {
        let _ = ctrlc::set_handler(move || {
            stop_all(&store, &docker);
            request_shutdown();
        });
    }
}
