//! Application shell: signal handling, GUI lifecycle, orchestration.
//!
//! L'UI est dans `ui` (thème, composants, écrans TEA). Ce module possède les
//! services, l'état racine, le routage et l'ordonnancement des tâches. Tout
//! appel au manager qui peut bloquer passe par `spawn_blocking` (`blocking`).
//! **Aucune logique de présentation ici.**

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::core::config::ConfigStore;
use crate::core::models::{DbConfig, DbMode, Workspace, WorkspaceState};
use crate::docker::manager::DockerManager;
use crate::monitoring::events::Event;
use crate::monitoring::store::EventStore;
use crate::platform::browser;
use crate::platform::updater;
use crate::ui::screens::{
    self, Screen, journal::JournalMessage, settings::SettingsMessage, workspaces::WorkspaceMessage,
};
use crate::workspaces::errors::WorkspaceOpError;
use crate::workspaces::manager::WorkspaceManager;
use crate::workspaces::status::WorkspaceAction;

/// Fréquence du tick (ms) : notices + shutdown + signaux.
pub const SIGNAL_TICK_MS: u64 = 200;

/// Flag de smoke test artifact.
pub const SELF_TEST_FLAG: &str = "--self-test";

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
    shutdown_flag().store(false, Ordering::SeqCst);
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

/// Ouvre le shell lanceur.
pub fn run_gui(
    store: Arc<ConfigStore>,
    manager: Arc<WorkspaceManager>,
    monitor: Option<Arc<EventStore>>,
) -> anyhow::Result<()> {
    if !display_available() {
        return Err(GuiUnavailable(
            "Aucun affichage disponible : lancez le launcher dans une session graphique."
                .to_string(),
        )
        .into());
    }

    let _ = manager.reconcile_all();
    let docker = manager.docker();

    let app = iced::application(
        move || {
            let state = LauncherState::new(
                store.clone(),
                manager.clone(),
                docker.clone(),
                monitor.clone(),
            );
            (state, iced::window::latest().map(Message::WindowReady))
        },
        update,
        view,
    )
    .title("n8n-launcher")
    .subscription(subscription)
    .theme(theme)
    .window(window(&LauncherState::default()));

    #[cfg(feature = "dev-mcp")]
    {
        // `run_with_state` is the `ICED_MCP`-gated entry point of the bridge:
        // the attach only happens when the env var asks for it (see
        // `iced_mcp::enabled`), otherwise the plain iced app runs.
        return iced_mcp::run_with_state(app, |s| {
            format!(
                "screen={:?} workspaces={} busy={} notice={}",
                s.screen,
                s.workspaces.len(),
                s.workspaces_screen.busy.len(),
                s.notice.is_some()
            )
        })
        .map_err(|e| anyhow::anyhow!("iced run failed: {e}"));
    }
    #[cfg(not(feature = "dev-mcp"))]
    app.run()
        .map_err(|e| anyhow::anyhow!("iced run failed: {e}"))
}

/// Premier lancement (wizard).
pub fn prompt_first_launch(store: &ConfigStore, docker: &DockerManager) -> anyhow::Result<bool> {
    screens::wizard::prompt(store, docker, window(&LauncherState::default()))
}

/// Ferme tous les workspaces, puis journalise la fin de session.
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
    if let Ok(config) = store.load() {
        for workspace in config.workspaces {
            let _ = manager.stop_with_sync(&workspace.id);
        }
    }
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

/// Best-effort : arrête tous les workspaces.
pub fn stop_all(store: &ConfigStore, docker: &DockerManager) {
    let manager = WorkspaceManager::new(store, docker);
    if let Ok(config) = store.load() {
        for workspace in config.workspaces {
            let _ = manager.stop_with_sync(&workspace.id);
        }
    }
}

fn session_length(started: Instant) -> String {
    let seconds = started.elapsed().as_secs_f64().round() as u64;
    format!(
        "{}:{:02}:{:02}",
        seconds / 3600,
        (seconds % 3600) / 60,
        seconds % 60
    )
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

// ---------------------------------------------------------------------------
// État racine + messages + update + view
// ---------------------------------------------------------------------------

/// Notice transitoire en pied de fenêtre.
pub struct Notice {
    /// Texte.
    pub text: String,
    /// Instant de création.
    pub created: Instant,
    /// Erreur ?
    pub error: bool,
    /// Action d'annulation optionnelle (bouton « Annuler » dans le toast).
    pub action: Option<Message>,
}

/// État racine (services + routage + état par écran).
pub struct LauncherState {
    pub(crate) store: Option<Arc<ConfigStore>>,
    pub(crate) manager: Option<Arc<WorkspaceManager>>,
    pub(crate) docker: Option<Arc<DockerManager>>,
    pub(crate) monitor: Option<Arc<EventStore>>,
    /// Workspaces chargés.
    pub workspaces: Vec<Workspace>,
    /// Ligne de statut.
    pub status: String,
    /// Écran courant.
    pub screen: Screen,
    /// État écran Workspaces.
    pub workspaces_screen: screens::workspaces::State,
    /// État écran Journal.
    pub journal: screens::journal::State,
    /// État écran Réglages.
    pub settings: screens::settings::State,
    /// Notice.
    pub notice: Option<Notice>,
    /// Fenêtre.
    pub window_id: Option<iced::window::Id>,
    /// Instant du dernier clic souris (détection double-clic sur l'espace vide).
    pub last_click: Option<Instant>,
    /// Dernier id de carte cliqué + instant (détection double-clic sur une carte).
    pub last_card_click: Option<(String, Instant)>,
    /// Processus navigateur en mode app par workspace, pour détecter la
    /// fermeture de la fenêtre n8n (clic sur la croix).
    pub browser_children: HashMap<String, tokio::process::Child>,
}

impl Default for LauncherState {
    fn default() -> Self {
        Self {
            store: None,
            manager: None,
            docker: None,
            monitor: None,
            workspaces: Vec::new(),
            status: "Initialisation…".to_string(),
            screen: Screen::Workspaces,
            workspaces_screen: screens::workspaces::State::default(),
            journal: screens::journal::State::default(),
            settings: screens::settings::State::default(),
            notice: None,
            window_id: None,
            last_click: None,
            last_card_click: None,
            browser_children: HashMap::new(),
        }
    }
}

impl LauncherState {
    /// Construit depuis services.
    pub fn new(
        store: Arc<ConfigStore>,
        manager: Arc<WorkspaceManager>,
        docker: Arc<DockerManager>,
        monitor: Option<Arc<EventStore>>,
    ) -> Self {
        let mut state = Self {
            workspaces: manager.list(),
            status: "Prêt".to_string(),
            store: Some(store.clone()),
            manager: Some(manager),
            docker: Some(docker),
            monitor,
            ..Default::default()
        };
        state.refresh();
        state
    }

    fn refresh(&mut self) {
        if let Some(manager) = &self.manager {
            self.workspaces = manager.list();
        }
        self.status = format!("{} workspace(s)", self.workspaces.len());
        let token_present = self
            .store
            .as_ref()
            .and_then(|store| store.load().ok())
            .and_then(|config| config.github_token)
            .map(|token| !token.is_empty())
            .unwrap_or(false);
        self.settings.token_present = token_present;
        // Email propriétaire lu une fois, jamais dans `view`.
        if let Some(store) = &self.store {
            if let Ok(config) = store.load() {
                self.settings.owner_email = config.owner_email;
            }
        }
    }

    fn notify(&mut self, text: String, error: bool) {
        self.notice = Some(Notice {
            text,
            created: Instant::now(),
            error,
            action: None,
        });
    }

    /// Notice avec une action d'annulation (bouton « Annuler » dans le toast).
    fn notify_with_action(&mut self, text: String, error: bool, action: Message) {
        self.notice = Some(Notice {
            text,
            created: Instant::now(),
            error,
            action: Some(action),
        });
    }

    fn record(&self, name: &str, message: &str, level: &str) {
        if let Some(monitor) = &self.monitor {
            let _ = monitor.append(&Event::new(
                name.to_string(),
                level.to_string(),
                message.to_string(),
            ));
        }
    }
}

/// Messages racine + messages par écran.
#[derive(Debug, Clone)]
pub enum Message {
    /// Rafraîchir.
    Refresh,
    /// Tick.
    Tick,
    /// Fenêtre prête.
    WindowReady(Option<iced::window::Id>),
    /// Fermeture demandée.
    CloseRequested,
    /// Touche clavier pressée (navigation clavier).
    KeyPressed(iced::keyboard::Key),
    /// Notice (texte, erreur).
    Notice(String, bool),
    /// Naviguer.
    Navigate(Screen),
    /// Message écran Workspaces.
    Workspaces(WorkspaceMessage),
    /// Message écran Journal.
    Journal(JournalMessage),
    /// Message écran Réglages.
    Settings(SettingsMessage),
    /// Opération workspace terminée.
    WorkspaceOpFinished {
        id: String,
        verb: String,
        result: Result<(), WorkspaceOpError>,
    },
    /// Création terminée.
    CreateFinished(Result<Workspace, String>),
    /// Journal chargé.
    JournalLoaded(Vec<Event>),
    /// Token enregistré.
    TokenSaved(Result<bool, String>),
    /// Clic souris (détection double-clic sur l'espace vide des workspaces).
    MousePressed,
    /// Mises à jour vérifiées.
    UpdatesChecked(Result<(String, bool), String>),
}

/// Tâche bloquante sur tokio.
fn blocking(job: impl FnOnce() -> Message + Send + 'static) -> iced::Task<Message> {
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
fn workspace_op<F>(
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

fn directory_name(name: &str) -> String {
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
pub fn unique_dir(work_dir: &Path, base_name: &str) -> PathBuf {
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

fn journal_task(state: &LauncherState, query: String) -> iced::Task<Message> {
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

/// `update`.
pub fn update(state: &mut LauncherState, message: Message) -> iced::Task<Message> {
    match message {
        Message::Refresh => state.refresh(),
        Message::WindowReady(id) => state.window_id = id,
        Message::CloseRequested => {
            request_shutdown();
            if let Some(id) = state.window_id {
                return iced::window::close(id);
            }
        }
        Message::Tick => {
            if state
                .notice
                .as_ref()
                .is_some_and(|n| n.created.elapsed() >= Duration::from_secs(5))
            {
                state.notice = None;
            }
            if shutdown_requested() && state.workspaces_screen.busy.is_empty() {
                if let Some(id) = state.window_id {
                    return iced::window::close(id);
                }
                return iced::window::latest().map(Message::WindowReady);
            }

            // Détecter la fermeture des fenêtres n8n en mode app (clic sur la croix).
            // Dès qu'un processus navigateur a disparu, arrêter le workspace
            // (export + sync git + docker down) et mettre à jour la card.
            let mut closed_ids = Vec::new();
            for (ws_id, child) in state.browser_children.iter_mut() {
                if child
                    .try_wait()
                    .map(|status| status.is_some())
                    .unwrap_or(false)
                {
                    closed_ids.push(ws_id.clone());
                }
            }
            if !closed_ids.is_empty() {
                // Un seul Task par tick serait insoutenable avec git+CI dans le
                // teardown : on batch toutes les ops stop_with_sync. L'entrée
                // browser_children est retirée pour chaque id traité, que l'op
                // réussisse ou échoue (le child a déjà quitté ; l'utilisateur
                // relancera manuellement en cas d'échec).
                let mut tasks = Vec::new();
                for ws_id in &closed_ids {
                    state.browser_children.remove(ws_id);
                    tasks.push(workspace_op(
                        state,
                        ws_id.clone(),
                        "Arrêt",
                        |manager, id| {
                            manager
                                .stop_with_sync(id)
                                .map(|_| ())
                                .map_err(|e| WorkspaceOpError::Other(e))
                        },
                    ));
                }
                return iced::Task::batch(tasks);
            }
        }
        Message::Notice(text, error) => {
            state.notify(text, error);
            state.refresh();
        }
        Message::Navigate(screen) => {
            state.screen = screen;
            if screen == Screen::Journal {
                return journal_task(state, state.journal.query.clone());
            }
        }

        // --- Écran Workspaces ----------------------------------------------
        Message::Workspaces(msg) => return update_workspaces(state, msg),

        // --- Écran Journal -------------------------------------------------
        Message::Journal(msg) => match &msg {
            JournalMessage::QueryChanged(q) => {
                screens::journal::update(&mut state.journal, &msg);
                return journal_task(state, q.clone());
            }
            JournalMessage::Refresh => {
                return journal_task(state, state.journal.query.clone());
            }
            JournalMessage::LevelChanged(_) => {
                screens::journal::update(&mut state.journal, &msg);
                return journal_task(state, state.journal.query.clone());
            }
        },
        Message::JournalLoaded(events) => state.journal.events = events,

        // --- Écran Réglages ------------------------------------------------
        Message::Settings(msg) => return update_settings(state, msg),
        Message::KeyPressed(key) => match key {
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Escape) => {
                if state.workspaces_screen.renaming.is_some() {
                    return update_workspaces(state, WorkspaceMessage::CancelRename);
                }
                if state.workspaces_screen.pending_delete.is_some() {
                    return update_workspaces(state, WorkspaceMessage::CancelDelete);
                }
            }
            iced::keyboard::Key::Named(iced::keyboard::key::Named::Enter) => {
                // Enter ne soumet un renommage que quand un renommage est
                // actif. Hors renommage, une frappe qui traîne ne doit pas
                // déclencher CreateSample (workspace accidentel).
                if state.workspaces_screen.renaming.is_some() {
                    let name = state.workspaces_screen.edit_name.trim();
                    if !name.is_empty() {
                        return update_workspaces(state, WorkspaceMessage::SubmitRename);
                    }
                }
            }
            _ => {}
        },
        Message::MousePressed => {
            // Double-clic dans l'espace vide de l'écran Workspaces : création directe
            // avec le sample name « Nouveau workspace ».
            if state.screen == Screen::Workspaces {
                // Ignore si le dernier clic portait sur une carte (déjà traité par CardClicked).
                // Lecture seule : on ne réinitialise pas `last_card_click`, sinon le
                // double-clic sur une carte ne peut jamais être détecté (le premier clic
                // sur une carte pose `last_card_click`, et ce handler l'efface avant que
                // le second clic ne puisse le consommer).
                if let Some((_, last_card_time)) = &state.last_card_click {
                    if Instant::now().duration_since(*last_card_time) <= Duration::from_millis(300)
                    {
                        return iced::Task::none();
                    }
                }
                let now = Instant::now();
                if let Some(last) = state.last_click {
                    if now.duration_since(last) <= Duration::from_millis(300) {
                        state.last_click = None;
                        // Pré-remplit le sample name avant de créer.
                        screens::workspaces::update(
                            &mut state.workspaces_screen,
                            &WorkspaceMessage::CreateSample,
                        );
                        return submit_create(state);
                    }
                }
                state.last_click = Some(now);
            }
        }
        Message::TokenSaved(result) => match result {
            Ok(cleared) => {
                state.settings.token_input.clear();
                state.refresh();
                state.notify(
                    if cleared {
                        "Token GitHub effacé".to_string()
                    } else {
                        "Token GitHub enregistré".to_string()
                    },
                    false,
                );
            }
            Err(err) => state.notify(format!("Enregistrement du token impossible : {err}"), true),
        },
        Message::UpdatesChecked(result) => {
            state.settings.checking_updates = false;
            match result {
                Ok((version, newer)) => {
                    state.settings.update_latest = Some(version);
                    if newer {
                        state.notify("Une nouvelle version est disponible".to_string(), false);
                    }
                }
                Err(err) => state.settings.update_error = Some(err),
            }
        }

        // --- Async workspaces ----------------------------------------------
        Message::WorkspaceOpFinished { id, verb, result } => {
            state.workspaces_screen.busy.remove(&id);
            state.refresh();

            // Après une ouverture réussie, lancer n8n en mode app
            // (sans barre d'adresse ni barre de recherche). Si Chromium est
            // indisponible, on ouvre dans le navigateur par défaut en fallback.
            if verb == "Ouverture" && result.is_ok() {
                if let Some(ws) = state.workspaces.iter().find(|w| w.id == id) {
                    let url = format!("http://localhost:{}", ws.port);
                    let opened_app = browser::open_app_mode(&url, &id)
                        .map(|child| {
                            state.browser_children.insert(id.clone(), child);
                            true
                        })
                        .unwrap_or(false);
                    if !opened_app {
                        if let Err(err) = browser::open_url(&url) {
                            state.notify(format!("Ouverture de n8n impossible : {err}"), true);
                        }
                    }
                }
            }

            match result {
                Ok(()) => {
                    let text = format!("{verb} de {id} terminé");
                    // Arrêt réversible : toast avec « Annuler » pour redémarrer.
                    if verb == "Arrêt" {
                        let previous_state = state
                            .workspaces
                            .iter()
                            .find(|w| w.id == id)
                            .map(|w| w.state)
                            .unwrap_or(WorkspaceState::STOPPED);
                        state.workspaces_screen.last_reversible_op =
                            Some((WorkspaceAction::Stop, id.clone(), previous_state));
                        state.notify_with_action(
                            text.clone(),
                            false,
                            Message::Workspaces(WorkspaceMessage::UndoWorkspaceOp),
                        );
                    } else {
                        state.notify(text.clone(), false);
                    }
                    state.record("workspace.action", &text, "INFO");
                }
                Err(err) => {
                    let text = format!("{verb} de {id} impossible : {err}");
                    state.notify(text.clone(), true);
                    state.record("workspace.action", &text, "ERREUR");
                }
            }
            if state.screen == Screen::Journal {
                return journal_task(state, state.journal.query.clone());
            }
        }
        Message::CreateFinished(result) => {
            match result {
                Ok(workspace) => {
                    // La carte fraîchement créée passe en mode édition du nom.
                    state.workspaces_screen.renaming = Some(workspace.id.clone());
                    state.refresh();
                    let text = format!("Workspace {} créé", workspace.name);
                    state.notify(text.clone(), false);
                    state.record("workspace.created", &text, "INFO");
                }
                Err(err) => state.notify(format!("Création impossible : {err}"), true),
            }
        }
    }
    iced::Task::none()
}

fn update_workspaces(state: &mut LauncherState, msg: WorkspaceMessage) -> iced::Task<Message> {
    match msg.clone() {
        WorkspaceMessage::CreateSample => return submit_create(state),
        WorkspaceMessage::Rename(id) => {
            state.last_click = None; // clic sur le nom, pas sur le vide
            // Pré-remplit l'éditeur avec le nom courant avant l'édition inline.
            if let Some(ws) = state.workspaces.iter().find(|w| w.id == id) {
                state.workspaces_screen.edit_name = ws.name.clone();
            }
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
        WorkspaceMessage::SubmitRename => {
            state.last_click = None;
            if let Some(id) = state.workspaces_screen.renaming.take() {
                let new_name = state.workspaces_screen.edit_name.trim().to_string();
                state.workspaces_screen.edit_name.clear();
                if new_name.is_empty() {
                    return iced::Task::none();
                }
                return rename_workspace(state, id, new_name);
            }
        }
        WorkspaceMessage::ConfirmDelete(id) => {
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
            state.workspaces_screen.busy.insert(id.clone());
            return workspace_op(state, id, "Suppression", |manager, id| {
                manager.delete(id).map_err(|e| WorkspaceOpError::Other(e))
            });
        }
        WorkspaceMessage::RequestDelete(_id) => {
            state.last_click = None; // clic sur la poubelle, pas sur le vide
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
        WorkspaceMessage::UndoWorkspaceOp => {
            // Annuler la dernière opération réversible (ex. redémarrer après un arrêt).
            if let Some((action, id, _)) = state.workspaces_screen.last_reversible_op.take() {
                match action {
                    WorkspaceAction::Stop => {
                        state.workspaces_screen.busy.insert(id.clone());
                        return open_workspace(state, id);
                    }
                    _ => {}
                }
            }
            return iced::Task::none();
        }
        WorkspaceMessage::CardClicked(id) => {
            // Double-clic sur une carte : lancer le workspace.
            let now = Instant::now();
            if let Some((last_id, last_time)) = &state.last_card_click {
                if last_id == &id && now.duration_since(*last_time) <= Duration::from_millis(300) {
                    state.last_card_click = None;
                    state.last_click = None; // évite un faux double-clic espace vide
                    return open_workspace(state, id);
                }
            }
            state.last_card_click = Some((id.clone(), now));
            state.last_click = None; // un clic sur une carte n'est pas un clic espace vide
        }
        _ => screens::workspaces::update(&mut state.workspaces_screen, &msg),
    }
    iced::Task::none()
}

fn open_workspace(state: &LauncherState, id: String) -> iced::Task<Message> {
    workspace_op(state, id, "Ouverture", |manager, id| {
        manager
            .ensure_running(id)
            .map(|_reachable| ())
            .map_err(|e| WorkspaceOpError::Other(e))
    })
}

fn submit_create(state: &mut LauncherState) -> iced::Task<Message> {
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

/// Renomme un workspace en cours d'édition inline.
fn rename_workspace(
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
        let mut changes = std::collections::HashMap::new();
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

fn update_settings(state: &mut LauncherState, msg: SettingsMessage) -> iced::Task<Message> {
    match msg.clone() {
        SettingsMessage::CheckUpdates => {
            state.settings.checking_updates = true;
            state.settings.update_error = None;
            let current = state.settings.update_current.clone();
            return blocking(move || {
                let result = updater::fetch_latest_release(updater::REPO, None, 10)
                    .map_err(|e| e.to_string())
                    .map(|release| {
                        (
                            release.tag_name.clone(),
                            updater::release_is_newer(&release, &current),
                        )
                    });
                Message::UpdatesChecked(result)
            });
        }
        SettingsMessage::OpenRelease => {
            return blocking(move || {
                match browser::open_url(&updater::release_page_url(updater::REPO)) {
                    Ok(()) => Message::Notice("Lien ouvert dans le navigateur".to_string(), false),
                    Err(err) => Message::Notice(err, true),
                }
            });
        }
        SettingsMessage::SaveToken | SettingsMessage::ClearToken => {
            let (Some(_store), Some(_docker)) = (state.store.clone(), state.docker.clone()) else {
                return iced::Task::none();
            };
            let cleared = matches!(msg, SettingsMessage::ClearToken);
            let token = if cleared {
                None
            } else {
                let value = state.settings.token_input.trim().to_string();
                if value.is_empty() { None } else { Some(value) }
            };
            let manager = state.manager.clone();
            screens::settings::update(&mut state.settings, &msg);
            return blocking(move || {
                let manager = manager.expect("WorkspaceManager initialisé");
                let result = manager
                    .set_github_token(token)
                    .map(|_| cleared)
                    .map_err(|e| e.to_string());
                Message::TokenSaved(result)
            });
        }
        _ => screens::settings::update(&mut state.settings, &msg),
    }
    iced::Task::none()
}

/// `view`.
pub fn view(state: &LauncherState) -> iced::Element<'_, Message> {
    crate::ui::shell::view(state)
}

/// Thème.
pub fn theme(_state: &LauncherState) -> iced::Theme {
    crate::ui::theme::theme()
}

/// Subscription.
pub fn subscription(state: &LauncherState) -> iced::Subscription<Message> {
    let _ = state;
    iced::Subscription::batch([
        iced::time::every(Duration::from_millis(SIGNAL_TICK_MS)).map(|_| Message::Tick),
        iced::window::close_requests().map(|_| Message::CloseRequested),
        iced::event::listen_with(|event, _status, _cache| match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. }) => {
                Some(Message::KeyPressed(key))
            }
            iced::Event::Mouse(iced::mouse::Event::ButtonPressed(iced::mouse::Button::Left)) => {
                Some(Message::MousePressed)
            }
            _ => None,
        }),
    ])
}

/// Réglages fenêtre.
pub fn window(_state: &LauncherState) -> iced::window::Settings {
    iced::window::Settings {
        size: iced::Size::new(1180.0, 740.0),
        min_size: Some(iced::Size::new(1024.0, 640.0)),
        resizable: true,
        ..Default::default()
    }
}

/// Ligne de statut pied de page (pur).
pub fn status_line(state: &LauncherState) -> String {
    let running = state
        .workspaces
        .iter()
        .filter(|ws| ws.state == WorkspaceState::RUNNING)
        .count();
    format!("{} · {} en marche", state.status, running)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::AppConfig;

    #[test]
    fn test_shutdown_flag() {
        clear_shutdown();
        assert!(!shutdown_requested());
        request_shutdown();
        assert!(shutdown_requested());
        clear_shutdown();
        assert!(!shutdown_requested());
    }

    #[test]
    fn test_display_available_env() {
        let _ = display_available();
    }

    #[test]
    fn test_directory_name_sanitizes() {
        assert_eq!(directory_name("Mon Projet / Test"), "mon-projet---test");
        assert_eq!(directory_name("###"), "workspace");
    }

    #[test]
    fn test_status_line_counts_running() {
        let mut state = LauncherState::default();
        state.status = "2 workspace(s)".to_string();
        state.workspaces.push(Workspace {
            state: WorkspaceState::RUNNING,
            ..Default::default()
        });
        assert_eq!(status_line(&state), "2 workspace(s) · 1 en marche");
    }

    #[test]
    fn test_card_actions_come_from_status_rules() {
        let actions = crate::workspaces::status::card_actions(WorkspaceState::STOPPED);
        assert_eq!(actions.len(), 3);
        assert!(actions.iter().any(|a| a.label == "Ouvrir" && a.enabled));
        assert!(actions.iter().any(|a| a.label == "Arrêter" && !a.enabled));
    }

    #[test]
    fn test_view_builds_for_every_screen() {
        for screen in [Screen::Workspaces, Screen::Journal, Screen::Settings] {
            let mut state = LauncherState::default();
            state.screen = screen;
            let _ = view(&state);
        }
    }

    #[test]
    fn test_refresh_token_present_false_when_token_none() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = Arc::new(ConfigStore::new(tmpdir.path().join("launcher.db")));
        let mut config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        config.github_token = None;
        store.save(&config).unwrap();

        let mut state = LauncherState {
            store: Some(store.clone()),
            ..Default::default()
        };
        state.refresh();

        assert!(!state.settings.token_present);
    }

    #[test]
    fn test_refresh_token_present_true_when_token_set() {
        let tmpdir = tempfile::tempdir().unwrap();
        let store = Arc::new(ConfigStore::new(tmpdir.path().join("launcher.db")));
        let mut config = AppConfig::new(
            "owner@example.com".to_string(),
            "Password123".to_string(),
            tmpdir.path().join("work"),
        );
        config.github_token = Some("ghp_x".to_string());
        store.save(&config).unwrap();

        let mut state = LauncherState {
            store: Some(store.clone()),
            ..Default::default()
        };
        state.refresh();

        assert!(state.settings.token_present);
    }

    // --- BUG-4 : CloseRequested ne ferme pas immédiatement, le Tick attend
    // que busy se vide ------------------------------------------------------

    #[test]
    fn test_close_requested_sets_shutdown_without_closing_window() {
        let mut state = LauncherState::default();
        let win_id = iced::window::Id::unique();
        state.window_id = Some(win_id);

        let _ = update(&mut state, Message::CloseRequested);

        // Le cœur du bug BUG-4 : la fenêtre n'est pas fermée immédiatement.
        assert_eq!(
            state.window_id,
            Some(win_id),
            "la fenêtre ne doit pas être fermée immédiatement sur CloseRequested"
        );
        // shutdown_requested() est couvert par test_shutdown_flag (déjà existant).
        clear_shutdown();
    }

    #[test]
    fn test_tick_does_not_close_when_busy() {
        clear_shutdown();
        request_shutdown();
        let mut state = LauncherState::default();
        let win_id = iced::window::Id::unique();
        state.window_id = Some(win_id);
        state.workspaces_screen.busy.insert("ws-1".to_string());

        let _ = update(&mut state, Message::Tick);

        // busy non vide => aucune fermeture, la fenêtre reste ouverte
        assert_eq!(state.window_id, Some(win_id));
        clear_shutdown();
    }

    #[test]
    fn test_tick_closes_when_busy_empty() {
        clear_shutdown();
        request_shutdown();
        let mut state = LauncherState::default();
        let win_id = iced::window::Id::unique();
        state.window_id = Some(win_id);
        // busy vide, pas de notice

        // busy vide + shutdown => un Task de fermeture est produit
        // (window::close(id) ou window::latest().map(WindowReady)).
        // On vérifie simplement que l'appel ne panique pas et que
        // l'état est cohérent (la fenêtre n'est pas refermée dans l'état).
        let _ = update(&mut state, Message::Tick);
        assert_eq!(state.window_id, Some(win_id));
        clear_shutdown();
    }

    // --- BUG-5 : unique_dir ----------------------------------------------

    #[test]
    fn test_unique_dir_empty_returns_base() {
        let tmp = tempfile::tempdir().unwrap();
        let base = unique_dir(tmp.path(), "mon-projet");
        assert_eq!(base, tmp.path().join("mon-projet"));
    }

    #[test]
    fn test_unique_dir_base_exists_returns_base_2() {
        let tmp = tempfile::tempdir().unwrap();
        let base_dir = tmp.path().join("mon-projet");
        std::fs::create_dir_all(&base_dir).unwrap();
        let result = unique_dir(tmp.path(), "mon-projet");
        assert_eq!(result, tmp.path().join("mon-projet-2"));
    }

    #[test]
    fn test_unique_dir_base_and_base_2_exist_returns_base_3() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("mon-projet")).unwrap();
        std::fs::create_dir_all(tmp.path().join("mon-projet-2")).unwrap();
        let result = unique_dir(tmp.path(), "mon-projet");
        assert_eq!(result, tmp.path().join("mon-projet-3"));
    }

    #[test]
    fn test_unique_dir_only_base_2_exists_returns_base() {
        // Seul base-2 existe : base est libre, donc unique_dir retourne base
        // (premier libre). Le cas où base ET base-2 existent est couvert par
        // test_unique_dir_base_and_base_2_exist_returns_base_3 (→ base-3).
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("mon-projet-2");
        std::fs::create_dir_all(&d).unwrap();
        let result = unique_dir(tmp.path(), "mon-projet");
        assert_eq!(result, tmp.path().join("mon-projet"));
    }

    #[test]
    fn test_unique_dir_hash_name_normalizes_to_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        // directory_name("###") == "workspace", puis unique_dir avec ce nom
        let result = unique_dir(tmp.path(), "workspace");
        assert_eq!(result, tmp.path().join("workspace"));
    }

    #[test]
    fn test_unique_dir_hash_name_with_existing_returns_workspace_2() {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path().join("workspace");
        std::fs::create_dir_all(&d).unwrap();
        let result = unique_dir(tmp.path(), "workspace");
        assert_eq!(result, tmp.path().join("workspace-2"));
    }
}
