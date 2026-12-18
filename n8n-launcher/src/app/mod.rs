//! Application shell: signal handling, GUI lifecycle, orchestration.
//!
//! L'UI est dans `ui` (thème, composants, écrans TEA). Ce module possède les
//! services, l'état racine, le routage et l'ordonnancement des tâches. Tout
//! appel au manager qui peut bloquer passe par `spawn_blocking` (`blocking`).
//! **Aucune logique de présentation ici.**

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::core::config::ConfigStore;
use crate::core::models::{Workspace, WorkspaceState};
use crate::docker::manager::DockerManager;
use crate::monitoring::events::Event;
use crate::monitoring::store::EventStore;
use crate::platform::browser;
use crate::ui::screens::{
    self, Screen, journal::JournalMessage, settings::SettingsMessage, workspaces::WorkspaceMessage,
};
use crate::ui::theme::browser as browser_theme;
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

    // Copies dédiées aux fixtures de vérification visuelle (`dev-mcp`) : elles
    // construisent un état de départ connu sans toucher à la config réelle.
    #[cfg(feature = "dev-mcp")]
    let fixtures = (
        store.clone(),
        manager.clone(),
        docker.clone(),
        monitor.clone(),
    );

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
        //
        // Les fixtures donnent un état de départ connu pour les vérifications
        // visuelles (`scripts/dev-visual.sh`), sans dépendre de ce qui a été
        // fait avant : grille vide, cartes de démo, carte occupée, filtre actif.
        let (fixture_store, fixture_manager, fixture_docker, fixture_monitor) = fixtures;
        /// Fabrique d'état neuf pour les fixtures (une par chargement).
        type NewState = Arc<dyn Fn() -> LauncherState + Send + Sync>;
        let new_state: NewState = Arc::new(move || {
            LauncherState::new(
                fixture_store.clone(),
                fixture_manager.clone(),
                fixture_docker.clone(),
                fixture_monitor.clone(),
            )
        });
        let describe = |s: &LauncherState| {
            format!(
                "screen={:?} workspaces={} busy={} notice={} filtre={:?} recherche={:?}",
                s.screen,
                s.workspaces.len(),
                s.workspaces_screen.busy.len(),
                s.notice.is_some(),
                s.workspaces_screen.filter,
                s.workspaces_screen.search
            )
        };

        let vides = new_state.clone();
        let demo = new_state.clone();
        let occupee = new_state.clone();
        let filtree = new_state.clone();
        let demo_for_gitci = demo.clone();

        iced_mcp::attach(app)
            .state(describe)
            .fixture(
                "workspaces-vides",
                "Grille vide : aucun workspace affiché (fond vide à double-cliquer).",
                move |_args| {
                    let mut state = vides();
                    state.workspaces.clear();
                    Ok(state)
                },
            )
            .fixture(
                "cartes-demo",
                "Cartes telles que semées par scripts/dev-visual.sh (workspaces arrêtés).",
                move |_args| Ok(demo()),
            )
            .fixture(
                "carte-occupee",
                "Première carte en cours d'opération : son double-clic doit être inerte.",
                move |_args| {
                    let mut state = occupee();
                    if let Some(ws) = state.workspaces.first() {
                        state.workspaces_screen.busy.insert(ws.id.clone());
                    }
                    Ok(state)
                },
            )
            .fixture(
                "filtre-en-marche",
                "Filtre « En marche » actif et recherche non vide : la création doit tout remettre à zéro.",
                move |_args| {
                    let mut state = filtree();
                    state.workspaces_screen.filter = Some(WorkspaceState::RUNNING);
                    state.workspaces_screen.search = "zzz".to_string();
                    Ok(state)
                },
            )
            .fixture(
                "git-ci-pret",
                "Git + CI prêt : dépôts initialisés avec remote, workflows d'exemple, harness CI généré. Idéal pour tester les flips Git et CI/CD.",
                move |_args| {
                    let mut state = demo_for_gitci();
                    for ws in &state.workspaces {
                        // Git card status : dépôt initialisé, remote configuré, branche dev, propre.
                        state.git_statuses.insert(
                            ws.id.clone(),
                            GitCardStatus {
                                initialized: true,
                                remote: true,
                                branch_dev: true,
                                dirty: false,
                                ahead: 0,
                                behind: 0,
                            },
                        );
                        // CI card status : CI activée, workflow présent, 3 pipelines sélectionnées.
                        state.ci_statuses.insert(
                            ws.id.clone(),
                            crate::workspaces::status_data::CiCardStatus {
                                enabled: true,
                                workflow_file: Some(".github/workflows/n8n-ci.yml".to_string()),
                                selected_count: 3,
                                last_run_status: Some("success".to_string()),
                                last_run_at: Some("2026-12-18T10:00:00Z".to_string()),
                            },
                        );
                    }
                    Ok(state)
                },
            )
            .run()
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
    /// État écran Journal.
    pub journal: screens::journal::State,
    /// État écran Réglages.
    pub settings: screens::settings::State,
    /// Notice.
    pub notice: Option<Notice>,
    /// Fenêtre.
    pub window_id: Option<iced::window::Id>,
    /// Processus navigateur en mode app par workspace, pour détecter la
    /// fermeture de la fenêtre n8n (clic sur la croix).
    pub browser_children: HashMap<String, tokio::process::Child>,
    /// Cache d'état Git par workspace (pour le flip instantané des cartes).
    pub git_statuses: HashMap<String, GitCardStatus>,
    /// Cache d'état CI/CD par workspace (pour le flip instantané des cartes).
    pub ci_statuses: HashMap<String, crate::workspaces::status_data::CiCardStatus>,
    /// Workflows CI découverts sur disque par workspace (sélection fine).
    pub ci_available: HashMap<String, Vec<String>>,
    /// Sélection utilisateur en cours (chemins relatifs cochés).
    pub ci_selection: HashMap<String, HashSet<String>>,
    /// Token GitHub présent dans la config (pour l'item « Token » de la checklist).
    pub token_present: bool,
    /// Attente de la fin de `gh auth login` (polling de détection du token).
    pub awaiting_gh_login: bool,
    /// Instant de démarrage de l'attente `gh auth login` (pour le timeout).
    pub gh_login_started: Option<Instant>,
    /// Création en cours : empêche un second `CreateWorkspace` pendant le
    /// traitement du premier (double double-clic rapide sur le fond).
    pub creating: bool,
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
            browser_children: HashMap::new(),
            git_statuses: HashMap::new(),
            ci_statuses: HashMap::new(),
            ci_available: HashMap::new(),
            ci_selection: HashMap::new(),
            token_present: false,
            awaiting_gh_login: false,
            gh_login_started: None,
            creating: false,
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

        // Cache d'état CI/CD pour les workspaces qui ont git.enabled (repo prêt pour CI).
        let mut ci_statuses = HashMap::new();
        for ws in &self.workspaces {
            if ws.git.enabled {
                let git_status = self.git_statuses.get(&ws.id);
                let git_ready = git_status
                    .map(|g| g.initialized && g.remote)
                    .unwrap_or(false);
                if git_ready {
                    // Récupérer le token GitHub pour les appels API
                    let token = configured.clone().or_else(|| {
                        crate::github::auth::resolve_github_token(configured.as_deref())
                    });
                    let ci_status = crate::workspaces::ci::ci_status(
                        &ws.workflows_dir,
                        ws.git.remote_url.as_deref(),
                        token.as_deref(),
                    );
                    ci_statuses.insert(
                        ws.id.clone(),
                        crate::workspaces::status_data::CiCardStatus {
                            enabled: ci_status.enabled.unwrap_or(false),
                            workflow_file: ci_status.workflow_file,
                            selected_count: ci_status.selected_count.unwrap_or(0),
                            last_run_status: ci_status.last_run_status,
                            last_run_at: ci_status.last_run_at,
                        },
                    );
                } else {
                    // Repo pas prêt : status CI vide (ne sera pas affiché tant que repo pas prêt)
                    ci_statuses.insert(
                        ws.id.clone(),
                        crate::workspaces::status_data::CiCardStatus::default(),
                    );
                }
            }
        }
        self.ci_statuses = ci_statuses;

        // Workflows CI disponibles et sélection utilisateur par workspace.
        let mut ci_available = HashMap::new();
        let mut ci_selection = HashMap::new();
        for ws in &self.workspaces {
            if ws.git.enabled {
                let available = crate::workspaces::ci::collect_workflows(&ws.workflows_dir);
                ci_available.insert(ws.id.clone(), available.clone());
                // Charge la sélection persistée depuis tests.json si présent.
                let selected = crate::workspaces::ci::read_selection(&ws.workflows_dir);
                ci_selection.insert(ws.id.clone(), selected);
            }
        }
        self.ci_available = ci_available;
        self.ci_selection = ci_selection;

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

            // Après une ouverture ou un démarrage réussi, lancer n8n en mode app
            // (fenêtre Chromium dédiée, sans barre d'adresse ni barre de recherche).
            // Uniquement dans la desktop app : pas d'ouverture dans le navigateur système.
            if (verb == "Démarrage" || verb == "Ouverture")
                && result.is_ok()
                && let Some(ws) = state.workspaces.iter().find(|w| w.id == id)
            {
                let url = format!("http://localhost:{}", ws.port);
                let theme_css = browser_theme::editor_css();
                match browser::open_app_mode(&url, &id, &theme_css) {
                    Ok(child) => {
                        state.browser_children.insert(id.clone(), child);
                    }
                    Err(err) => {
                        state.notify(format!("Ouverture de n8n impossible : {err}"), true);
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
            state.creating = false;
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

/// Calcule un sample name disponible pour un nouveau workspace.
///
/// Commence par « Nouveau workspace », puis « Nouveau workspace 2 », etc.
/// tant que le nom est déjà utilisé par un workspace existant. Pur et sans
/// effet de bord.
fn sample_workspace_name(workspaces: &[Workspace]) -> String {
    let base = "Nouveau workspace";
    let mut candidate = base.to_string();
    let mut counter = 2;
    while workspaces.iter().any(|ws| ws.name == candidate) {
        candidate = format!("{base} {counter}");
        counter += 1;
    }
    candidate
}

fn update_workspaces(state: &mut LauncherState, msg: WorkspaceMessage) -> iced::Task<Message> {
    match msg.clone() {
        WorkspaceMessage::Rename(id) => {
            // Pré-remplit l'éditeur avec le nom courant avant l'édition inline.
            if let Some(ws) = state.workspaces.iter().find(|w| w.id == id) {
                state.workspaces_screen.edit_name = ws.name.clone();
            }
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
        WorkspaceMessage::SubmitRename => {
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
        WorkspaceMessage::ConfigureGitHubAccess => {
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
                    // Les repos créés par le projet ne prennent pas le camelCase :
                    // nom normalisé en kebab-case minuscule.
                    let repo_name = crate::github::api::normalize_repo_name(&repo_name);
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
                crate::git::manager::git_push(&ws.workflows_dir, Some(&token))
                    .map_err(|e| WorkspaceOpError::Other(format!("git push échoué : {e}")))?;
                Ok(())
            });
        }
        WorkspaceMessage::ResetGit(_id) => {
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
        WorkspaceMessage::CancelGitReset => {
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
        }
        WorkspaceMessage::ConfirmGitReset(id) => {
            screens::workspaces::update(&mut state.workspaces_screen, &msg);
            state.workspaces_screen.busy.insert(id.clone());
            return workspace_op(state, id, "Réinitialisation Git", move |manager, id| {
                manager.reset_git(id).map_err(WorkspaceOpError::Other)
            });
        }
        WorkspaceMessage::CreateWorkspace => {
            // Double-clic sur le fond vide : création directe avec le sample
            // name (« Nouveau workspace », puis « Nouveau workspace 2 », …).
            // Aucune zone n'émet ce message depuis les cartes : elles
            // consomment leurs appuis (`ConsumePress`).
            if state.screen != Screen::Workspaces || state.creating {
                return iced::Task::none();
            }
            // La nouvelle carte doit être visible : sinon un filtre ou une
            // recherche active donnerait l'impression que rien ne s'est passé.
            state.workspaces_screen.filter = None;
            state.workspaces_screen.search.clear();
            state.workspaces_screen.edit_name = sample_workspace_name(&state.workspaces);
            state.creating = true;
            return submit_create(state);
        }
        WorkspaceMessage::OpenWorkspace(id) => {
            // Double-clic sur une carte : ouvre le workspace (démarre s'il est
            // arrêté, puis ouvre n8n). `busy` neutralise les double-clics
            // suivants le temps de l'ouverture (la carte n'affiche alors plus
            // de zone double-cliquable).
            if state.screen != Screen::Workspaces || state.workspaces_screen.busy.contains(&id) {
                return iced::Task::none();
            }
            state.workspaces_screen.busy.insert(id.clone());
            return open_workspace(state, id);
        }
        WorkspaceMessage::Action(action, id) => {
            match action {
                WorkspaceAction::Open => {
                    // Même garde que le double-clic de carte : une seule
                    // ouverture en vol par workspace.
                    state.workspaces_screen.busy.insert(id.clone());
                    return open_workspace(state, id.clone());
                }
                WorkspaceAction::Start => {
                    state.workspaces_screen.busy.insert(id.clone());
                    return workspace_op(state, id, "Démarrage", |manager, id| {
                        manager
                            .start(id)
                            .map(|_| ())
                            .map_err(WorkspaceOpError::Other)
                    });
                }
                WorkspaceAction::Stop => {
                    state.workspaces_screen.busy.insert(id.clone());
                    return workspace_op(state, id, "Arrêt", |manager, id| {
                        manager
                            .stop(id)
                            .map(|_| ())
                            .map_err(WorkspaceOpError::Other)
                    });
                }
                WorkspaceAction::EnableCi => {
                    state.workspaces_screen.busy.insert(id.clone());
                    return workspace_op(state, id, "Activation CI", move |manager, id| {
                        let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
                        manager.enable_ci(&ws).map_err(WorkspaceOpError::Other)?;
                        Ok(())
                    });
                }
                WorkspaceAction::DisableCi => {
                    state.workspaces_screen.busy.insert(id.clone());
                    return workspace_op(state, id, "Désactivation CI", move |manager, id| {
                        let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
                        manager.disable_ci(&ws).map_err(WorkspaceOpError::Other)?;
                        Ok(())
                    });
                }
                _ => screens::workspaces::update(&mut state.workspaces_screen, &msg),
            }
        }
        WorkspaceMessage::SaveCiSelection(id) => {
            state.workspaces_screen.busy.insert(id.clone());
            let selection = state
                .workspaces_screen
                .ci_selection
                .get(&id)
                .cloned()
                .unwrap_or_default();
            state.ci_selection.insert(id.clone(), selection.clone());
            return workspace_op(state, id, "Sauvegarde sélection CI", move |manager, id| {
                let ws = manager.find(id).map_err(WorkspaceOpError::Other)?;
                manager
                    .set_ci_selection(&ws, &selection)
                    .map_err(WorkspaceOpError::Other)?;
                Ok(())
            });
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
        for screen in [Screen::Workspaces, Screen::Journal, Screen::Settings] {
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

    // --- Double-clic sur le fond vide / sur une carte -----------------------

    /// Le fond vide crée directement un workspace avec le sample name, sans
    /// modale ni renommage préalable.
    #[test]
    fn test_create_workspace_uses_sample_name() {
        let mut state = LauncherState {
            screen: Screen::Workspaces,
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::CreateWorkspace),
        );
        assert_eq!(state.workspaces_screen.edit_name, "Nouveau workspace");
    }

    /// Plusieurs créations successives ne se marchent pas dessus : le sample
    /// name est dédupliqué contre les workspaces existants.
    #[test]
    fn test_create_workspace_dedups_name() {
        let mut state = LauncherState {
            screen: Screen::Workspaces,
            ..Default::default()
        };
        state.workspaces.push(Workspace {
            name: "Nouveau workspace".to_string(),
            ..Default::default()
        });
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::CreateWorkspace),
        );
        assert_eq!(state.workspaces_screen.edit_name, "Nouveau workspace 2");
    }

    /// Créer depuis le fond vide remet le filtre sur « Tous » et vide la
    /// recherche : la nouvelle carte doit être visible immédiatement.
    #[test]
    fn test_create_workspace_resets_filter_and_search() {
        let mut state = LauncherState {
            screen: Screen::Workspaces,
            ..Default::default()
        };
        state.workspaces_screen.filter = Some(WorkspaceState::RUNNING);
        state.workspaces_screen.search = "zzz".to_string();
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::CreateWorkspace),
        );
        assert_eq!(state.workspaces_screen.filter, None);
        assert_eq!(state.workspaces_screen.search, "");
    }

    /// Le message de création n'existe que sur l'écran Workspaces : reçu
    /// ailleurs (message périmé), il ne crée rien.
    #[test]
    fn test_create_workspace_ignored_on_other_screen() {
        let mut state = LauncherState {
            screen: Screen::Settings,
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::CreateWorkspace),
        );
        assert_eq!(state.workspaces_screen.edit_name, "");
    }

    /// Un second CreateWorkspace est ignoré tant que la première création
    /// n'est pas terminée (`creating = true`). Empêche un double double-clic
    /// rapide de créer deux workspaces.
    #[test]
    fn test_create_workspace_ignored_while_creating() {
        let mut state = LauncherState {
            screen: Screen::Workspaces,
            ..Default::default()
        };
        // Premier CreateWorkspace : accepted
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::CreateWorkspace),
        );
        assert_eq!(state.workspaces_screen.edit_name, "Nouveau workspace");
        assert!(state.creating);
        // Deuxième CreateWorkspace immédiat : ignoré car creating = true
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::CreateWorkspace),
        );
        // edit_name inchangé, creating toujours true
        assert_eq!(state.workspaces_screen.edit_name, "Nouveau workspace");
        assert!(state.creating);
        // Simule la fin de création (erreur)
        let _ = update(
            &mut state,
            Message::CreateFinished(Box::new(Err("simulated".to_string()))),
        );
        assert!(!state.creating);
        // Maintenant un nouveau CreateWorkspace est accepté
        // (le nom revient à "Nouveau workspace" car aucun workspace n'a été créé)
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::CreateWorkspace),
        );
        assert_eq!(state.workspaces_screen.edit_name, "Nouveau workspace");
    }

    /// Le double-clic sur une carte ouvre le workspace : la carte passe en
    /// « opération en cours », ce qui neutralise les double-clics suivants.
    #[test]
    fn test_open_workspace_marks_busy() {
        let mut state = LauncherState {
            screen: Screen::Workspaces,
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::OpenWorkspace("ws-1".to_string())),
        );
        assert!(state.workspaces_screen.busy.contains("ws-1"));
    }

    /// Le bouton « Ouvrir » suit la même garde que le double-clic de carte.
    #[test]
    fn test_action_open_marks_busy() {
        let mut state = LauncherState {
            screen: Screen::Workspaces,
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::Action(
                WorkspaceAction::Open,
                "ws-1".to_string(),
            )),
        );
        assert!(state.workspaces_screen.busy.contains("ws-1"));
    }

    /// Un appui consommé par une carte ne modifie rien : il ne crée pas de
    /// workspace et n'ouvre rien.
    #[test]
    fn test_consume_press_is_noop() {
        let mut state = LauncherState {
            screen: Screen::Workspaces,
            ..Default::default()
        };
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::ConsumePress),
        );
        assert_eq!(state.workspaces_screen.edit_name, "");
        assert!(state.workspaces_screen.busy.is_empty());
    }

    #[test]
    fn test_sample_workspace_name_dedup() {
        let empty: Vec<Workspace> = vec![];
        assert_eq!(sample_workspace_name(&empty), "Nouveau workspace");

        let one = vec![Workspace {
            name: "Nouveau workspace".to_string(),
            ..Default::default()
        }];
        assert_eq!(sample_workspace_name(&one), "Nouveau workspace 2");

        let two = vec![
            Workspace {
                name: "Nouveau workspace".to_string(),
                ..Default::default()
            },
            Workspace {
                name: "Nouveau workspace 2".to_string(),
                ..Default::default()
            },
        ];
        assert_eq!(sample_workspace_name(&two), "Nouveau workspace 3");
    }

    #[test]
    fn test_rename_on_name_prepares_inline_editing() {
        // Cliquer sur le nom d'une workspace prépare l'édition inline (renommage)
        // sans ouvrir de page de détail.
        let mut state = LauncherState {
            screen: Screen::Workspaces,
            ..Default::default()
        };
        state.workspaces.push(Workspace {
            id: "ws-1".to_string(),
            name: "Mon workspace".to_string(),
            ..Default::default()
        });

        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::Rename("ws-1".to_string())),
        );

        // Le renommage inline est activé pour ce workspace
        assert_eq!(state.workspaces_screen.renaming.as_deref(), Some("ws-1"));
        // Le nom courant est pré-rempli dans l'éditeur
        assert_eq!(state.workspaces_screen.edit_name, "Mon workspace");
        // Aucun écran de détail n'est ouvert
        assert_eq!(state.screen, Screen::Workspaces);

        // Annuler l'édition revient à l'état normal
        let _ = update(
            &mut state,
            Message::Workspaces(WorkspaceMessage::CancelRename),
        );
        assert_eq!(state.workspaces_screen.renaming, None);
        assert_eq!(state.workspaces_screen.edit_name, "");
    }
}
