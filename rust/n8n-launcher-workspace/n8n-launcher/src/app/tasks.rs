//! Tâches bloquantes et opérations asynchrones de l'UI.
//!
//! Toutes les opérations qui peuvent bloquer (Docker, git, système de fichiers)
//! passent par `spawn_blocking` via `blocking`. `workspace_op` réutilise
//! `state.manager` (Arc partagé) plutôt que de reconstruire un
//! `WorkspaceManager` à chaque appel (REF-1).

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::app::lifecycle::session_length;
use crate::core::config::ConfigStore;
use crate::core::models::{DbConfig, DbMode, Workspace, WorkspaceState};
use crate::docker::manager::DockerManager;
use crate::monitoring::events::Event;
use crate::monitoring::store::EventStore;
use crate::platform::browser;
use crate::platform::updater;
use crate::ui::screens::{
    self, journal::JournalMessage, settings::SettingsMessage, workspaces::WorkspaceMessage,
};
use crate::workspaces::errors::WorkspaceOpError;
use crate::workspaces::manager::WorkspaceManager;
use crate::workspaces::status::WorkspaceAction;

use super::{LauncherState, Message, SIGNAL_TICK_MS};

/// Tâche bloquante sur tokio.
pub(crate) fn blocking(job: impl FnOnce() -> Message + Send + 'static) -> iced::Task<Message> {
    iced::Task::future(async move {
        match tokio::task::spawn_blocking(job).await {
            Ok(message) => message,
            Err(err) => Message::Notice(format!("Tâche interrompue : {err}"), true),
        }
    })
}

/// Opération manager non bloquante.
/// Réutilise `state.manager` (Arc partagé) au lieu de reconstruire un
/// WorkspaceManager à chaque appel (REF-1).
pub(crate) fn workspace_op<F>(
    state: &LauncherState,
    id: String,
    verb: &'static str,
    operation: F,
) -> iced::Task<Message>
where
    F: Fn(&WorkspaceManager, &str) -> Result<(), WorkspaceOpError> + Send + 'static,
{
    let Some(manager) = state.manager.clone() else {
        return iced::Task::none();
    };
    blocking(move || {
        let result = operation(&manager, &id);
        Message::WorkspaceOpFinished {
            id,
            verb: verb.to_string(),
            result,
        }
    })
}

/// Retourne le premier chemin `work_dir/base_name` qui n'existe pas encore.
///
/// Si `work_dir/base_name` existe, on tente `base_name-2`, `base_name-3`, …
/// jusqu'à trouver un nom libre. Utilisé par `submit_create` pour éviter que
/// deux workspaces dont les noms se normalisent de la même façon (par exemple
/// "Test One" et "Test-One" donnent tous deux `test-one`) ne partagent le
/// même dossier de workflows.
///
/// # Panics
///
/// Ne panique jamais.
pub(crate) fn unique_dir(work_dir: &Path, base_name: &str) -> PathBuf {
    let mut counter: u32 = 1;
    loop {
        let candidate = if counter == 1 {
            work_dir.join(base_name)
        } else {
            work_dir.join(format!("{base_name}-{counter}"))
        };
        if !candidate.exists() {
            return candidate;
        }
        counter += 1;
    }
}

pub(crate) fn directory_name(name: &str) -> String {
    let base: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let trimmed = base.trim_matches('-');
    if trimmed.is_empty() {
        "workspace".to_string()
    } else {
        trimmed.to_string()
    }
}

pub(crate) fn journal_task(state: &LauncherState, query: String) -> iced::Task<Message> {
    let Some(monitor) = state.monitor.clone() else {
        return iced::Task::none();
    };
    let level = state.journal.level.clone();
    blocking(move || {
        let events = monitor
            .search_events(
                if query.trim().is_empty() {
                    None
                } else {
                    Some(&query)
                },
                None,
                level.as_deref(),
                None,
                None,
                Some(200),
            )
            .map(|mut e| {
                e.reverse();
                e
            });
        match events {
            Ok(events) => Message::JournalLoaded(events),
            Err(err) => Message::Notice(format!("Journal indisponible : {err}"), true),
        }
    })
}

pub(crate) fn submit_create(state: &mut LauncherState) -> iced::Task<Message> {
    let (Some(store), Some(_docker)) = (state.store.clone(), state.docker.clone()) else {
        return iced::Task::none();
    };
    let manager = state.manager.clone();
    let name = state.workspaces_screen.edit_name.trim().to_string();
    if name.is_empty() {
        state.notify("Le nom du workspace est requis".to_string(), true);
        return iced::Task::none();
    }
    blocking(move || {
        let manager = manager.expect("WorkspaceManager initialisé");
        let work_dir = store
            .load()
            .ok()
            .map(|config| config.work_dir)
            .unwrap_or_else(|| PathBuf::from("."));
        let base = directory_name(&name);
        let workflows_dir = unique_dir(&work_dir, &base);
        // Port généré dynamiquement : None => le manager choisit le premier port libre à partir de 5678.
        // Pas de base Postgres par défaut.
        let result = manager.create(
            &name,
            workflows_dir,
            Some(DbConfig::new(DbMode::NONE)),
            None,
            None,
        );
        Message::CreateFinished(result.map_err(|e| e.to_string()))
    })
}

pub(crate) fn rename_workspace(
    state: &mut LauncherState,
    id: String,
    new_name: String,
) -> iced::Task<Message> {
    let (Some(_store), Some(_docker)) = (state.store.clone(), state.docker.clone()) else {
        return iced::Task::none();
    };
    let manager = state.manager.clone();
    state.workspaces_screen.busy.insert(id.clone());
    blocking(move || {
        let manager = manager.expect("WorkspaceManager initialisé");
        let mut changes = HashMap::new();
        changes.insert("name".to_string(), new_name);
        let result = manager
            .update(&id, &changes)
            .map(|_| ())
            .map_err(|e| WorkspaceOpError::Other(e));
        Message::WorkspaceOpFinished {
            id,
            verb: "Renommage".to_string(),
            result,
        }
    })
}
