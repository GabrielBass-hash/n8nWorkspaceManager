//! Persistance des événements `tracing` dans l'`EventStore`.
//!
//! Seuls WARN et ERROR sont recopiés : le journal est un outil de diagnostic,
//! pas une copie de tous les logs. Le layer partage l'`EventStore` via `Arc`
//! pour que les écritures faites par l'application et celles du layer
//! aboutissent dans la même base.

use std::sync::Arc;

use tracing::field::{Field, Visit};
use tracing::{Event as TracingEvent, Level, Metadata};
use tracing_subscriber::layer::{Context, Layer};
use tracing_subscriber::registry::LookupSpan;

use crate::monitoring::events::Event;
use crate::monitoring::store::EventStore;

/// Layer `tracing` qui recopie les WARN/ERROR dans l'`EventStore`.
pub struct EventStoreLayer {
    store: Arc<EventStore>,
}

impl EventStoreLayer {
    /// Construit un layer qui écrit dans *store*.
    pub fn new(store: Arc<EventStore>) -> Self {
        Self { store }
    }

    fn record(&self, metadata: &Metadata<'_>, message: String) {
        let level = metadata.level().as_str().to_string();
        let event = Event::new(metadata.target().to_string(), level, message);
        // Le journal ne doit jamais faire échouer la journalisation applicative.
        let _ = self.store.append(&event);
    }
}

impl<S> Layer<S> for EventStoreLayer
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_event(&self, event: &TracingEvent<'_>, _ctx: Context<'_, S>) {
        let metadata = event.metadata();
        if !matches!(*metadata.level(), Level::WARN | Level::ERROR) {
            return;
        }
        let mut visitor = MessageVisitor::default();
        event.record(&mut visitor);
        self.record(metadata, visitor.message);
    }
}

/// Récupère le champ `message` d'un événement `tracing`.
#[derive(Default)]
struct MessageVisitor {
    message: String,
}

impl Visit for MessageVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        if field.name() == "message" {
            self.message = format!("{value:?}");
        }
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "message" {
            self.message = value.to_string();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tracing_subscriber::layer::SubscriberExt;

    #[test]
    fn test_layer_persiste_warn_et_error_seulement() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(EventStore::with_path(dir.path().join("events.db"), 30).unwrap());
        let subscriber = tracing_subscriber::registry().with(EventStoreLayer::new(store.clone()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!("attention");
            tracing::error!("échec");
            tracing::info!("ignoré");
        });

        let events = store.latest_events(10).unwrap();
        assert_eq!(events.len(), 2);
        let levels: Vec<&str> = events.iter().map(|e| e.level.as_str()).collect();
        assert!(levels.contains(&"WARN"));
        assert!(levels.contains(&"ERROR"));
        assert!(!levels.contains(&"INFO"));
    }

    #[test]
    fn test_layer_message_est_conserve() {
        let dir = tempfile::tempdir().unwrap();
        let store = Arc::new(EventStore::with_path(dir.path().join("events.db"), 30).unwrap());
        let subscriber = tracing_subscriber::registry().with(EventStoreLayer::new(store.clone()));

        tracing::subscriber::with_default(subscriber, || {
            tracing::warn!("message lisible");
        });

        let events = store.latest_events(10).unwrap();
        assert_eq!(events.len(), 1);
        assert!(events[0].message.contains("message lisible"));
        assert_eq!(events[0].level, "WARN");
    }
}
