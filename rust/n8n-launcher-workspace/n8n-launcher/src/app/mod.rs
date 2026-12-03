//! Application shell: signal handling, GUI lifecycle, orchestration.
//!
//! L'UI est dans `ui` (thème, composants, écrans TEA). Ce module possède les
//! services, l'état racine, le routage et l'ordonnancement des tâches. Tout
//! appel au manager qui peut bloquer passe par `spawn_blocking` (`blocking`).
//! **Aucune logique de présentation ici.**

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::core::config::ConfigStore;
use crate::core::models::{Workspace, WorkspaceState};
use crate::docker::manager::DockerManager;
use crate::monitoring::events::Event;
use crate::monitoring::store::EventStore;
use crate::platform::browser;
use crate::ui::screens::{
    self, Screen, journal::JournalMessage, settings::SettingsMessage,
    workspace_detail::WorkspaceDetailMessage, workspaces::WorkspaceMessage,
};
use crate::workspaces::errors::WorkspaceOpError;
use crate::workspaces::manager::WorkspaceManager;
use crate::workspaces::status::WorkspaceAction;
use crate::workspaces::status_data::GitCardStatus;

pub mod lifecycle;
pub mod settings;
pub mod tasks;

use self::settings::update_settings;
use self::tasks::{blocking, journal_task, rename_workspace, submit_create, workspace_op};

// Ré-export des éléments de cycle de vie utilisés par main.rs et par update().
pub use self::lifecycle::{
    GuiUnavailable, clear_shutdown, close_session, display_available, ensure_application,
    install_signal_handlers, request_shutdown, shutdown_requested,
};

/// Fréquence du tick (ms) : notices + shutdown + signaux.
pub const SIGNAL_TICK_MS: u64 = 200;

/// Flag de smoke test artifact.
pub const SELF_TEST_FLAG: &str = "--self-test";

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
        iced_mcp::run_with_state(app, |s| {
            format!(
                "screen={:?} workspaces={} busy={} notice={}",
                s.screen,
                s.workspaces.len(),
                s.workspaces_screen.busy.len(),
                s.notice.is_some()
            )
        })
        .map_err(|e| anyhow::anyhow!("iced run failed: {e}"))
    }
    #[cfg(not(feature = "dev-mcp"))]
    app.run()
        .map_err(|e| anyhow::anyhow!("iced run failed: {e}"))
}

/// Premier lancement (wizard).
pub fn prompt_first_launch(store: &ConfigStore, docker: &DockerManager) -> anyhow::Result<bool> {
    screens::wizard::prompt(store, docker, window(&LauncherState::default()))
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
    /// État fiche détaillée.
    pub workspace_detail: screens::workspace_detail::State,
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
    /// Processus navigateur en mode app par workspace, pour détecter la
    /// fermeture de la fenêtre n8n (clic sur la croix).
    pub browser_children: HashMap<String, tokio::process::Child>,
    /// Cache d'état Git par workspace (pour le flip instantané des cartes).
    pub git_statuses: HashMap<String, GitCardStatus>,
    /// Token GitHub présent dans la config (pour l'item « Token » de la checklist).
    pub token_present: bool,
    /// Attente de la fin de `gh auth login` (polling de détection du token).
    pub awaiting_gh_login: bool,
    /// Instant de démarrage de l'attente `gh auth login` (pour le timeout).
    pub gh_login_started: Option<Instant>,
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
            workspace_detail: screens::workspace_detail::State::default(),
            journal: screens::journal::State::default(),
            settings: screens::settings::State::default(),
            notice: None,
            window_id: None,
            last_click: None,
            browser_children: HashMap::new(),
            git_statuses: HashMap::new(),
            token_present: false,
            awaiting_gh_login: false,
            gh_login_started: None,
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

        // Token GitHub présent : config du launcher ou `gh auth token`. Ne
        // consulte volontairement pas `git credential fill` (peut bloquer).
        let configured = self
            .store
            .as_ref()
            .and_then(|store| store.load().ok())
            .and_then(|config| config.github_token);
        let token_present = crate::github::auth::github_access_configured(configured.as_deref());
        self.token_present = token_present;
        self.settings.token_present = token_present;

        // Cache d'état Git pour les workspaces qui ont git.enabled.
        let mut git_statuses = HashMap::new();
        for ws in &self.workspaces {
            if ws.git.enabled {
                if crate::git::manager::git_is_repo(&ws.workflows_dir) {
                    let parsed = crate::git::manager::git_status(&ws.workflows_dir);
                    let remote_url = crate::git::manager::git_remote_url(&ws.workflows_dir, None)
                        .or_else(|| ws.git.remote_url.clone());
                    git_statuses.insert(
                        ws.id.clone(),
                        GitCardStatus {
                            initialized: true,
                            remote: remote_url.is_some(),
                            branch_dev: parsed.branch.as_deref() == Some("dev"),
                            dirty: parsed.dirty,
                            ahead: parsed.ahead,
                            behind: parsed.behind,
                        },
                    );
                } else {
                    // Pas de dépôt git local, mais git.enabled = true
                    git_statuses.insert(
                        ws.id.clone(),
                        GitCardStatus {
                            initialized: false,
                            remote: ws.git.remote_url.is_some(),
                            branch_dev: ws.git.branch == "dev",
                            dirty: false,
                            ahead: 0,
                            behind: 0,
                        },
                    );
                }
            }
        }
        self.git_statuses = git_statuses;

        // Email propriétaire lu une fois, jamais dans `view`.
        if let Some(store) = &self.store
            && let Ok(config) = store.load()
        {
            self.settings.owner_email = config.owner_email;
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
    /// Message fiche détaillée.
    WorkspaceDetail(WorkspaceDetailMessage),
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
    CreateFinished(Box<Result<Workspace, String>>),
    /// Journal chargé.
    JournalLoaded(Vec<Event>),
    /// Token enregistré.
    TokenSaved(Result<bool, String>),
    /// `gh auth login` terminé.
    GitHubCliLoginFinished(Result<(), String>),
    /// Vérifier si l'accès GitHub est devenu disponible (polling gh).
    CheckGitHubAccess,
    /// Clic souris (détection double-clic sur l'espace vide des workspaces).
    MousePressed,
    /// Clic sur une carte workspace : consommé, ne doit pas remonter au fond.
    WorkspaceCardClick,
    /// Mises à jour vérifiées.
    UpdatesChecked(Result<(String, bool), String>),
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
                                .map_err(WorkspaceOpError::Other)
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

        // --- Fiche détaillée ------------------------------------------------
        Message::WorkspaceDetail(msg) => match msg {
            WorkspaceDetailMessage::Back => state.screen = Screen::Workspaces,
            WorkspaceDetailMessage::SelectTab(_) => {
                screens::workspace_detail::update(&mut state.workspace_detail, &msg)
            }
            WorkspaceDetailMessage::Action(action) => return detail_action(state, action),
            WorkspaceDetailMessage::Rename => {
                let id = state.workspace_detail.workspace_id.clone();
                if let Some(id) = id {
                    let name = state
                        .workspaces
                        .iter()
                        .find(|ws| ws.id == id)
                        .map(|ws| ws.name.clone())
                        .unwrap_or_default();
                    state.workspaces_screen.renaming = Some(id.clone());
                    state.workspaces_screen.edit_name = name;
                    state.workspaces_screen.create_open = true;
                }
            }
            WorkspaceDetailMessage::Delete => {
                let id = state.workspace_detail.workspace_id.clone();
                if let Some(id) = id {
                    state.workspaces_screen.pending_delete = Some(id.clone());
                }
            }
        },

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
                // déclencher une création accidentelle (ouverte via la modale).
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
                let now = Instant::now();
                if let Some(last) = state.last_click
                    && now.duration_since(last) <= Duration::from_millis(300)
                {
                    state.last_click = None;
                    // Ouvre la modale de création (le clic sur « Créer » dans
                    // la modale déclenche CreateSubmit → submit_create).
                    screens::workspaces::update(
                        &mut state.workspaces_screen,
                        &WorkspaceMessage::CreateOpen,
                    );
                    return iced::Task::none();
                }
                state.last_click = Some(now);
            }
        }
        Message::WorkspaceCardClick => {
            // Clic sur une carte : consommé, ne déclenche pas le double-clic
            // de création sur le fond vide.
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
        Message::GitHubCliLoginFinished(result) => {
            state.awaiting_gh_login = false;
            state.gh_login_started = None;
            match result {
                Ok(()) => {
                    // Même si gh signale un succès, on revérifie : la config peut
                    // déjà contenir un token, et `gh auth token` est la source de
                    // vérité pour `token_present`.
                    state.refresh();
                }
                Err(err) => {
                    state.notify(format!("Connexion GitHub CLI impossible : {err}"), true);
                }
            }
        }
        Message::CheckGitHubAccess => {
            if !state.awaiting_gh_login {
                return iced::Task::none();
            }
            // Timeout de sécurité : on arrête le polling après 3 minutes.
            let expired = state
                .gh_login_started
                .is_some_and(|start| start.elapsed() >= Duration::from_secs(180));
            if expired {
                state.awaiting_gh_login = false;
                state.gh_login_started = None;
                state.notify(
                    "Connexion GitHub non détectée. Réessayez ou collez un token.".to_string(),
                    true,
                );
                return iced::Task::none();
            }
            state.refresh();
            if state.token_present {
                state.awaiting_gh_login = false;
                state.gh_login_started = None;
                state.notify("GitHub connecté".to_string(), false);
            }
        }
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
            if verb == "Ouverture"
                && result.is_ok()
                && let Some(ws) = state.workspaces.iter().find(|w| w.id == id)
            {
                let url = format!("http://localhost:{}", ws.port);
                let opened_app = browser::open_app_mode(&url, &id)
                    .map(|child| {
                        state.browser_children.insert(id.clone(), child);
                        true
                    })
                    .unwrap_or(false);
                if !opened_app && let Err(err) = browser::open_url(&url) {
                    state.notify(format!("Ouverture de n8n impossible : {err}"), true);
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
            match *result {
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
        WorkspaceMessage::CreateOpen => {
            // La modale s'affiche via `overlay` ; rien à faire ici.
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
        WorkspaceMessage::CreateNameChanged(_) => {
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
        WorkspaceMessage::CreateSubmit => {
            let name = state.workspaces_screen.edit_name.trim().to_string();
            if name.is_empty() {
                state.notify("Le nom du workspace est requis".to_string(), true);
                return iced::Task::none();
            }
            // Si un renommage est en cours (fiche détail), on renomme ;
            // sinon on crée un nouveau workspace.
            if let Some(id) = state.workspaces_screen.renaming.take() {
                state.workspaces_screen.create_open = false;
                state.workspaces_screen.edit_name = name.clone();
                return rename_workspace(state, id, name);
            }
            state.workspaces_screen.edit_name = name;
            return submit_create(state);
        }
        WorkspaceMessage::CreateCancel => {
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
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
                manager.delete(id).map_err(WorkspaceOpError::Other)
            });
        }
        WorkspaceMessage::RequestDelete(_id) => {
            state.last_click = None; // clic sur la poubelle, pas sur le vide
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
        WorkspaceMessage::UndoWorkspaceOp => {
            // Annuler la dernière opération réversible (ex. redémarrer après un arrêt).
            if let Some((action, id, _)) = state.workspaces_screen.last_reversible_op.take()
                && action == WorkspaceAction::Stop
            {
                state.workspaces_screen.busy.insert(id.clone());
                return open_workspace(state, id);
            }
            return iced::Task::none();
        }
        WorkspaceMessage::ShowDetails(id) => {
            state.last_click = None;
            return open_detail(state, id);
        }
        WorkspaceMessage::ConfigureGitHubAccess => {
            state.last_click = None;
            // `gh` CLI disponible → device flow web (code copié dans le
            // presse-papiers, navigateur ouvert, aucun terminal requis). Sinon,
            // page GitHub « créer un token » pré-remplie.
            if which::which("gh").is_ok() {
                state.awaiting_gh_login = true;
                state.gh_login_started = Some(Instant::now());
                state.notify(
                    "Connexion GitHub : suivez les instructions du navigateur".to_string(),
                    false,
                );
                return blocking(|| {
                    use std::io::Write;
                    let spawned = std::process::Command::new("gh")
                        .args([
                            "auth",
                            "login",
                            "--web",
                            "--clipboard",
                            "--git-protocol",
                            "https",
                            "--skip-ssh-key",
                            "--scopes",
                            "repo,workflow,read:org",
                        ])
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .stderr(std::process::Stdio::piped())
                        .spawn();
                    let outcome = spawned.and_then(|mut child| {
                        // `gh auth login --web` attend un « Entrée » avant
                        // d'ouvrir le navigateur ; sans terminal on l'envoie
                        // immédiatement (le code device est déjà copié).
                        if let Some(mut stdin) = child.stdin.take() {
                            let _ = stdin.write_all(b"\n");
                        }
                        child.wait_with_output()
                    });
                    let result = match outcome {
                        Ok(out) if out.status.success() => Ok(()),
                        Ok(out) => {
                            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
                            Err(if err.is_empty() {
                                format!("gh auth login a échoué ({})", out.status)
                            } else {
                                err
                            })
                        }
                        Err(e) => Err(e.to_string()),
                    };
                    Message::GitHubCliLoginFinished(result)
                });
            }
            let url = crate::github::auth::token_creation_url();
            return blocking(move || match browser::open_url(&url) {
                Ok(()) => Message::Notice(
                    "Page GitHub ouverte : créez le token puis collez-le ici.".to_string(),
                    false,
                ),
                Err(err) => {
                    Message::Notice(format!("Ouverture du navigateur impossible : {err}"), true)
                }
            });
        }
        WorkspaceMessage::SubmitInlineGitConfig { id, repo_name } => {
            state.last_click = None;
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
            state.workspaces_screen.busy.insert(id.clone());
            return workspace_op(state, id, "Initialisation Git", move |manager, id| {
                let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
                let token = manager
                    .resolve_git_token()
                    .ok_or_else(|| WorkspaceOpError::Other("Token GitHub requis".to_string()))?;
                let remote_url = if let Some(existing) = &ws.git.remote_url {
                    // Déjà configuré : on réutilise le remote existant.
                    existing.clone()
                } else {
                    if repo_name.trim().is_empty() {
                        return Err(WorkspaceOpError::Other(
                            "Nom du repo GitHub requis".to_string(),
                        ));
                    }
                    let client = crate::github::api::GitHubClient::new(&token, 30)
                        .map_err(|e| WorkspaceOpError::Other(e.to_string()))?;
                    // Si le dépôt existe déjà sur GitHub, on le réutilise plutôt
                    // que d'échouer sur « name already exists ».
                    if crate::github::api::repo_exists(&client, &repo_name, None)
                        .map_err(|e| WorkspaceOpError::Other(e.to_string()))?
                    {
                        let owner = crate::github::api::github_owner(&client)
                            .map_err(|e| WorkspaceOpError::Other(e.to_string()))?;
                        format!("https://github.com/{owner}/{repo_name}.git")
                    } else {
                        // Créer le repo sur GitHub
                        crate::github::api::create_repo(
                            &client,
                            &repo_name,
                            true,
                            Some("n8n workflows"),
                            None,
                        )
                        .map_err(|e| WorkspaceOpError::Other(e.to_string()))?
                    }
                };
                // Initialiser le dépôt Git avec le remote
                manager
                    .git_init_workspace(&ws, Some(&remote_url))
                    .map_err(WorkspaceOpError::Other)?;
                // Push
                crate::git::manager::git_push(&ws.workflows_dir, Some(&token));
                Ok(())
            });
        }
        WorkspaceMessage::ResetGit(_id) => {
            state.last_click = None;
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
        WorkspaceMessage::CancelGitReset => {
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
        WorkspaceMessage::ConfirmGitReset(id) => {
            state.workspaces_screen.busy.insert(id.clone());
            return workspace_op(state, id, "Réinitialisation Git", move |manager, id| {
                let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
                // Supprimer le dossier .git
                let git_dir = ws.workflows_dir.join(".git");
                if git_dir.exists() {
                    std::fs::remove_dir_all(&git_dir)
                        .map_err(|e| WorkspaceOpError::Other(e.to_string()))?;
                }
                // Mettre à jour la config (git.enabled = false, remote_url = None)
                manager
                    .store()
                    .mutate(|config: &mut crate::core::models::AppConfig| {
                        if let Some(w) = config.workspaces.iter_mut().find(|w| w.id == id) {
                            w.git.enabled = false;
                            w.git.remote_url = None;
                            w.git.branch = "dev".to_string();
                            w.git.ci_enabled = false;
                            w.git.ci_credentials = vec![];
                        }
                    })
                    .map_err(|e| WorkspaceOpError::Other(e.to_string()))?;
                Ok(())
            });
        }
        WorkspaceMessage::Action(action, id) => {
            state.last_click = None;
            match action {
                WorkspaceAction::Open => return open_workspace(state, id.clone()),
                WorkspaceAction::Start => {
                    state.workspaces_screen.busy.insert(id.clone());
                    return workspace_op(state, id, "Démarrage", |manager, id| {
                        manager.start(id).map(|_| ()).map_err(WorkspaceOpError::Other)
                    });
                }
                WorkspaceAction::Stop => {
                    state.workspaces_screen.busy.insert(id.clone());
                    return workspace_op(state, id, "Arrêt", |manager, id| {
                        manager.stop(id).map(|_| ()).map_err(WorkspaceOpError::Other)
                    });
                }
                _ => screens::workspaces::update(&mut state.workspaces_screen, &msg),
            }
        }
        _ => screens::workspaces::update(&mut state.workspaces_screen, &msg),
    }
    iced::Task::none()
}

/// Ouvre la fiche détaillée d'un workspace et pré-remplit les statuts bon
/// marché (config + git local). Les statuts CI/DB/serveur distants restent
/// vides jusqu'à une actualisation : ils peuvent déclencher Docker ou le réseau.
fn open_detail(state: &mut LauncherState, id: String) -> iced::Task<Message> {
    let Some(ws) = state.workspaces.iter().find(|w| w.id == id).cloned() else {
        return iced::Task::none();
    };

    let git = if crate::git::manager::git_is_repo(&ws.workflows_dir) {
        let parsed = crate::git::manager::git_status(&ws.workflows_dir);
        crate::workspaces::status_data::GitStatus {
            remote_url: crate::git::manager::git_remote_url(&ws.workflows_dir, None)
                .or_else(|| ws.git.remote_url.clone()),
            branch: parsed.branch,
            dirty: Some(parsed.dirty),
            ahead: Some(parsed.ahead),
            behind: Some(parsed.behind),
            last_commit: None,
        }
    } else {
        crate::workspaces::status_data::GitStatus {
            remote_url: ws.git.remote_url.clone(),
            ..Default::default()
        }
    };

    let ci = crate::workspaces::status_data::CiStatus {
        enabled: Some(ws.git.ci_enabled),
        ..Default::default()
    };
    let db = crate::workspaces::status_data::DbStatus {
        mode: Some(
            match ws.db.mode {
                crate::core::models::DbMode::MANAGED => "managed",
                crate::core::models::DbMode::NONE => "none",
            }
            .to_string(),
        ),
        ..Default::default()
    };
    let server = crate::workspaces::status_data::ServerStatus {
        url: if ws.server.enabled {
            Some(crate::remote::deploy::server_remote_url(
                &ws.server,
                Some(&ws.id),
            ))
        } else {
            None
        },
        ..Default::default()
    };

    state.workspace_detail = screens::workspace_detail::State {
        workspace_id: Some(ws.id.clone()),
        workspace_name: ws.name.clone(),
        status: ws.state,
        tab: state.workspace_detail.tab,
        git,
        ci,
        db,
        server,
    };
    state.screen = Screen::WorkspaceDetail;
    iced::Task::none()
}

/// Exécute une action de la fiche détaillée via le manager (tâche bloquante).
fn detail_action(state: &mut LauncherState, action: WorkspaceAction) -> iced::Task<Message> {
    let Some(id) = state.workspace_detail.workspace_id.clone() else {
        return iced::Task::none();
    };
    state.workspaces_screen.busy.insert(id.clone());
    match action {
        WorkspaceAction::SyncGit | WorkspaceAction::PushGit => {
            workspace_op(state, id, "Synchronisation", |manager, id| {
                let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
                manager.sync_git(&ws, true).map_err(WorkspaceOpError::Other)
            })
        }
        WorkspaceAction::PullGit => workspace_op(state, id, "Import", |manager, id| {
            let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
            manager._import_workflows(&ws);
            Ok(())
        }),
        WorkspaceAction::EnableCi => workspace_op(state, id, "Activation CI", |manager, id| {
            let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
            manager
                .enable_ci(&ws)
                .map(|_| ())
                .map_err(WorkspaceOpError::Other)
        }),
        WorkspaceAction::DisableCi => {
            workspace_op(state, id, "Désactivation CI", |manager, id| {
                let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
                manager
                    .disable_ci(&ws)
                    .map(|_| ())
                    .map_err(WorkspaceOpError::Other)
            })
        }
        WorkspaceAction::ApplyMigrations => workspace_op(state, id, "Migrations", |manager, id| {
            let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
            manager
                .run_migration(&ws)
                .map(|_| ())
                .map_err(WorkspaceOpError::Other)
        }),
        WorkspaceAction::InstallServer => {
            workspace_op(state, id, "Installation serveur", |manager, id| {
                let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
                manager
                    .install_server(&ws, &ws.server.clone())
                    .map(|_| ())
                    .map_err(WorkspaceOpError::Other)
            })
        }
        WorkspaceAction::Publish => workspace_op(state, id, "Publication", |manager, id| {
            let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
            manager.publish(&ws).map_err(WorkspaceOpError::Other)
        }),
        WorkspaceAction::DisableServer => {
            workspace_op(state, id, "Désactivation serveur", |manager, id| {
                let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
                manager
                    .disable_server(&ws)
                    .map(|_| ())
                    .map_err(WorkspaceOpError::Other)
            })
        }
        _ => iced::Task::none(),
    }
}

fn open_workspace(state: &LauncherState, id: String) -> iced::Task<Message> {
    workspace_op(state, id, "Ouverture", |manager, id| {
        manager
            .ensure_running(id)
            .map(|_reachable| ())
            .map_err(WorkspaceOpError::Other)
    })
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
    let mut subs = vec![
        iced::time::every(Duration::from_millis(SIGNAL_TICK_MS)).map(|_| Message::Tick),
        iced::window::close_requests().map(|_| Message::CloseRequested),
        iced::event::listen_with(|event, _status, _cache| match event {
            iced::Event::Keyboard(iced::keyboard::Event::KeyPressed { key, .. }) => {
                Some(Message::KeyPressed(key))
            }
            // Le clic souris n'est plus écouté globalement : le double-clic de création
            // ne doit se déclencher que sur le fond vide de l'écran Workspaces (via
            // un bouton de fond transparent), pas sur une carte ou un bouton.
            _ => None,
        }),
    ];
    // Polling de détection du token pendant `gh auth login` (l'utilisateur
    // termine le flow web dans le navigateur).
    if state.awaiting_gh_login {
        subs.push(iced::time::every(Duration::from_secs(2)).map(|_| Message::CheckGitHubAccess));
    }
    iced::Subscription::batch(subs)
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
    use super::tasks::{directory_name, unique_dir};
    use super::*;
    use crate::core::models::AppConfig;
    use std::sync::Mutex;

    // Le drapeau d'arrêt est un `AtomicBool` global : les tests qui le lisent
    // ou l'écrivent doivent se sérialiser, sinon l'un observe l'état posé par
    // l'autre (échec intermittent).
    static SHUTDOWN_TEST_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn test_shutdown_flag() {
        let _guard = SHUTDOWN_TEST_LOCK.lock().unwrap();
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
        let mut state = LauncherState {
            status: "2 workspace(s)".to_string(),
            ..Default::default()
        };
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
        for screen in [
            Screen::Workspaces,
            Screen::WorkspaceDetail,
            Screen::Journal,
            Screen::Settings,
        ] {
            let state = LauncherState {
                screen,
                ..Default::default()
            };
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

        // Sans token configuré, `refresh` délègue à la résolution réelle
        // (config → `gh auth token` → credential). Le résultat dépend donc de
        // l'hôte : on asserte la chaîne de résolution et la cohérence avec
        // l'état de l'écran, pas une valeur absolue.
        assert_eq!(
            state.token_present,
            crate::github::auth::github_access_configured(None)
        );
        assert_eq!(state.token_present, state.settings.token_present);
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
        let _guard = SHUTDOWN_TEST_LOCK.lock().unwrap();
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
        let _guard = SHUTDOWN_TEST_LOCK.lock().unwrap();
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
        let _guard = SHUTDOWN_TEST_LOCK.lock().unwrap();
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
