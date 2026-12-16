//! Logging bootstrap.
//! Port de `src/n8n_launcher/monitoring/bootstrap.py`.

use std::sync::Arc;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

use crate::core::paths::logs_dir;
use crate::monitoring::layer::EventStoreLayer;
use crate::monitoring::store::EventStore;

/// Ouvre le journal persistant et installe le subscriber `tracing`.
///
/// Le subscriber combine un filtre (`RUST_LOG`, défaut `info`), une sortie
/// texte et le layer [`EventStoreLayer`] qui recopie WARN/ERROR dans le journal.
/// Retourne le store partagé pour que `main` y ajoute les événements de session.
pub fn bootstrap_logging() -> Result<Arc<EventStore>, String> {
    let _log_dir = logs_dir()?;
    let store = Arc::new(EventStore::new().map_err(|e| e.to_string())?);
    install_subscriber(store.clone());
    Ok(store)
}

/// Installe le subscriber global une seule fois.
///
/// `try_init` échoue silencieusement si un subscriber est déjà installé (tests
/// ou second appel), ce qui évite un panic tout en gardant le journal.
fn install_subscriber(store: Arc<EventStore>) {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(tracing_subscriber::fmt::layer())
        .with(EventStoreLayer::new(store))
        .try_init();
}

pub fn capture_exceptions() {
    // No-op stub
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_capture_exceptions_is_noop() {
        capture_exceptions();
    }

    #[test]
    fn test_bootstrap_logging_returns_store() {
        // Un subscriber global peut déjà être installé ; bootstrap_logging doit
        // quand même retourner un store utilisable.
        let result = bootstrap_logging();
        assert!(result.is_ok());
    }
}
