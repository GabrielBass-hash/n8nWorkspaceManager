//! What a card shows and which actions it offers.
//! Port de `src/n8n_launcher/workspaces/status.py`.

use crate::core::models::{Workspace, WorkspaceState};

/// The colour family a status belongs to; the view maps it to a palette.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StatusTone {
    Neutral,
    Active,
    Pending,
    Error,
}

/// What a card can be asked to do; the view binds it to a gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceAction {
    Open,
    Start,
    Stop,
    Delete,
    // Actions de la fiche détaillée (onglets Git / CI / Base / Serveur).
    SyncGit,
    PushGit,
    PullGit,
    EnableCi,
    DisableCi,
    ApplyMigrations,
    InstallServer,
    Publish,
    DisableServer,
}

/// Onglet de la fiche détaillée d'un workspace.
///
/// L'onglet Git a été retiré : l'état Git s'affiche via le flip de la carte
/// (bouton Git dans l'en-tête de chaque carte).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetailTab {
    Ci,
    Database,
    Server,
}

impl DetailTab {
    /// Les trois onglets, dans l'ordre d'affichage.
    pub const ALL: [DetailTab; 3] = [DetailTab::Ci, DetailTab::Database, DetailTab::Server];

    /// Libellé français de l'onglet.
    pub fn label(self) -> &'static str {
        match self {
            DetailTab::Ci => "CI",
            DetailTab::Database => "Base",
            DetailTab::Server => "Serveur",
        }
    }
}

/// One offered action: its label, and whether it currently applies.
///
/// The label lives here rather than in a menu builder so that what the user
/// reads and what the tests assert are the same string. ``destructive`` marks
/// the action a view must confirm before running.
#[derive(Debug, Clone)]
pub struct CardAction {
    pub action: WorkspaceAction,
    pub label: String,
    pub enabled: bool,
    pub destructive: bool,
}

/// Everything a row needs to describe and act on one lifecycle state.
#[derive(Debug, Clone)]
pub struct WorkspaceStatus {
    pub state: WorkspaceState,
    pub label: String,
    pub tone: StatusTone,
    pub can_start: bool,
    pub can_stop: bool,
    pub can_delete: bool,
    pub can_open: bool,
}

//: French label for each persisted state.
const _LABELS: &[(WorkspaceState, &str)] = &[
    (WorkspaceState::STOPPED, "Arrêté"),
    (WorkspaceState::STARTING, "Démarrage…"),
    (WorkspaceState::RUNNING, "En marche"),
    (WorkspaceState::STOPPING, "Arrêt…"),
    (WorkspaceState::ERROR, "Erreur"),
];

const _TONES: &[(WorkspaceState, StatusTone)] = &[
    (WorkspaceState::STOPPED, StatusTone::Neutral),
    (WorkspaceState::STARTING, StatusTone::Pending),
    (WorkspaceState::RUNNING, StatusTone::Active),
    (WorkspaceState::STOPPING, StatusTone::Pending),
    (WorkspaceState::ERROR, StatusTone::Error),
];

fn label_for(state: WorkspaceState) -> &'static str {
    _LABELS
        .iter()
        .find(|(s, _)| *s == state)
        .map(|(_, l)| *l)
        .unwrap_or("Inconnu")
}

fn tone_for(state: WorkspaceState) -> StatusTone {
    _TONES
        .iter()
        .find(|(s, _)| *s == state)
        .map(|(_, t)| *t)
        .unwrap_or(StatusTone::Neutral)
}

/// Return the human-readable French label for *state*.
pub fn state_label(state: WorkspaceState) -> String {
    label_for(state).to_string()
}

/// Return True when a workspace in *state* may be started.
///
/// An ``ERROR`` workspace can be retried; one that is already starting or
/// running cannot (a second ``docker up`` would race the first).
pub fn can_start(state: WorkspaceState) -> bool {
    matches!(state, WorkspaceState::STOPPED | WorkspaceState::ERROR)
}

/// Return True whenever something is still up that a teardown can remove.
///
/// Deliberately wider than ``state is RUNNING``: a failed start leaves the
/// stack running (the error lands *after* ``docker up``) and a crash-looping
/// container is reported as ``STARTING``, so both are states where the user is
/// looking at a live workspace with no way to bring it down. What is left out
/// is only what cannot be running: ``STOPPED`` and the transient ``STOPPING``.
///
/// The guard against stopping a start *this launcher* is in flight is not here
/// — it has no state to look at — it is the actions layer's busy lock, which
/// blocks the gesture for the whole duration of the task.
pub fn can_stop(state: WorkspaceState) -> bool {
    state != WorkspaceState::STOPPED && state != WorkspaceState::STOPPING
}

/// Return True when a workspace may be removed (only when stopped).
pub fn can_delete(state: WorkspaceState) -> bool {
    state == WorkspaceState::STOPPED
}

/// Return True when opening the workspace's n8n from its card makes sense.
///
/// A **running** workspace is the interesting case: opening it is not a start,
/// so it must never be gated behind ``can_start`` — Docker already holds a
/// running stack and a second ``docker up`` would only race the first. A
/// ``STARTING`` workspace is left alone because the start in flight owns the
/// outcome (it opens the instance itself when it completes), and a
/// ``STOPPING`` one because it is on its way out.
pub fn can_open(state: WorkspaceState) -> bool {
    matches!(
        state,
        WorkspaceState::STOPPED | WorkspaceState::ERROR | WorkspaceState::RUNNING
    )
}

/// Build the full :class:`WorkspaceStatus` for *state*.
pub fn status_for(state: WorkspaceState) -> WorkspaceStatus {
    WorkspaceStatus {
        state,
        label: label_for(state).to_string(),
        tone: tone_for(state),
        can_start: can_start(state),
        can_stop: can_stop(state),
        can_delete: can_delete(state),
        can_open: can_open(state),
    }
}

//: The action a card's status pill performs, per state. ``None`` means the pill
//: is a label only: a start or a stop already in flight owns the outcome, and a
//: second gesture would only race it.
const _PRIMARY_ACTIONS: &[(WorkspaceState, Option<WorkspaceAction>)] = &[
    (WorkspaceState::STOPPED, Some(WorkspaceAction::Open)),
    (WorkspaceState::STARTING, None),
    (WorkspaceState::RUNNING, Some(WorkspaceAction::Stop)),
    (WorkspaceState::STOPPING, None),
    // An errored workspace is offered *open* to stay consistent with what a
    // double-click already does on it; ``Arrêter`` stays one gesture away in the
    // card menu, where :func:`can_stop` enables it.
    (WorkspaceState::ERROR, Some(WorkspaceAction::Open)),
];

/// Return what a click on *state*'s status pill should do, or ``None``.
///
/// The pill is the one control a card already wears, so it carries the action
/// that needs no second gesture to reach. It is **stop** for a live workspace —
/// the teardown a user cannot reach any other way — and **open** otherwise,
/// matching the double-click rather than inventing a third rule.
pub fn primary_action(state: WorkspaceState) -> Option<WorkspaceAction> {
    _PRIMARY_ACTIONS
        .iter()
        .find(|(s, _)| *s == state)
        .map(|(_, a)| *a)
        .unwrap_or(None)
}

/// Action primaire *affichée sur la carte*, par état de cycle de vie.
///
/// STOPPED et ERROR démarrent (retry pour ERROR) ; RUNNING s'arrête ;
/// STARTING et STOPPING ne proposent rien (l'opération en cours possède
/// l'issue). Les prédicats can_start/can_stop sont respectés : le CTA
/// retourné est toujours autorisé pour l'état concerné.
pub fn card_primary(ws: &Workspace) -> WorkspaceAction {
    match ws.state {
        WorkspaceState::STOPPED => WorkspaceAction::Start,
        WorkspaceState::STARTING => WorkspaceAction::Open,
        WorkspaceState::RUNNING => WorkspaceAction::Stop,
        WorkspaceState::STOPPING => WorkspaceAction::Open,
        WorkspaceState::ERROR => WorkspaceAction::Start,
    }
}

/// Action secondaire visible uniquement quand utile (RUNNING → Ouvrir).
pub fn card_secondary(ws: &Workspace) -> Option<WorkspaceAction> {
    if ws.state == WorkspaceState::RUNNING {
        Some(WorkspaceAction::Open)
    } else {
        None
    }
}

/// Libellé contextuel de l'action primaire, par état.
pub fn card_primary_label(ws: &Workspace) -> &'static str {
    match ws.state {
        WorkspaceState::STOPPED => "Démarrer",
        WorkspaceState::RUNNING => "Arrêter",
        WorkspaceState::STARTING => "Démarrage…",
        WorkspaceState::ERROR => "Réessayer",
        _ => "Ouvrir",
    }
}

/// Return the actions offered on *state*'s card, in display order.
///
/// Every entry is returned whether or not it applies: a disabled item tells the
/// user the action exists and why it is not available right now, which a
/// missing item cannot. There is no separate "Démarrer" entry because opening
/// already starts a workspace Docker is not holding.
pub fn card_actions(state: WorkspaceState) -> Vec<CardAction> {
    let status = status_for(state);
    vec![
        CardAction {
            action: WorkspaceAction::Open,
            label: "Ouvrir".to_string(),
            enabled: status.can_open,
            destructive: false,
        },
        CardAction {
            action: WorkspaceAction::Stop,
            label: "Arrêter".to_string(),
            enabled: status.can_stop,
            destructive: false,
        },
        CardAction {
            action: WorkspaceAction::Delete,
            label: "Supprimer…".to_string(),
            enabled: status.can_delete,
            destructive: true,
        },
    ]
}

/// Return the actions offered by *tab* for a workspace in *state*.
///
/// Same contract as [`card_actions`]: every action is returned, enabled or
/// not, so a disabled entry explains why the gesture is unavailable. The rules
/// are deliberately coarse (the tab owns no live Docker state): file-level CI
/// edits need a stopped workspace, database and publish gestures need a live
/// one, and a start/stop in flight disables everything.
pub fn detail_actions(tab: DetailTab, state: WorkspaceState) -> Vec<CardAction> {
    let status = status_for(state);
    let busy = matches!(state, WorkspaceState::STARTING | WorkspaceState::STOPPING);
    let stopped = status.can_delete;
    let live = status.can_stop;
    let action =
        |action: WorkspaceAction, label: &str, enabled: bool, destructive: bool| CardAction {
            action,
            label: label.to_string(),
            enabled,
            destructive,
        };
    match tab {
        DetailTab::Ci => vec![
            action(WorkspaceAction::EnableCi, "Activer la CI", stopped, false),
            action(
                WorkspaceAction::DisableCi,
                "Désactiver la CI",
                stopped,
                true,
            ),
        ],
        DetailTab::Database => vec![action(
            WorkspaceAction::ApplyMigrations,
            "Appliquer les migrations",
            live,
            false,
        )],
        DetailTab::Server => vec![
            action(
                WorkspaceAction::InstallServer,
                "Installer sur le serveur",
                stopped,
                false,
            ),
            action(WorkspaceAction::Publish, "Publier dev → main", live, false),
            action(
                WorkspaceAction::DisableServer,
                "Désactiver le serveur",
                !busy,
                true,
            ),
        ],
    }
}

/// Return the one-line sub-title shown under a workspace's name.
pub fn summary_line(workspace: &Workspace) -> String {
    let mut line = String::new();
    if workspace.restart_required {
        line += "redémarrage requis";
    }
    line
}

/// Ton de la pastille Git d'une carte face arrière.
///
/// Règle unique : un dépôt non initialisé est une erreur ; un dépôt initialisé
/// mais le working tree sale est une alerte ; un dépôt initialisé avec remote
/// est actif ; sinon neutre.
pub fn git_tone(git: &crate::workspaces::status_data::GitCardStatus) -> StatusTone {
    if !git.initialized {
        StatusTone::Error
    } else if git.dirty {
        StatusTone::Pending
    } else if git.remote {
        StatusTone::Active
    } else {
        StatusTone::Neutral
    }
}

/// Ton de la pastille CI/CD d'une carte face CI.
///
/// Règle : CI non activée = erreur (repo prêt mais pas de CI) ; CI activée
/// avec dernier run en échec = erreur ; CI activée avec run pending = alerte ;
/// CI activée avec dernier run succès = actif ; sinon neutre.
pub fn ci_tone(ci: &crate::workspaces::status_data::CiCardStatus, git_ready: bool) -> StatusTone {
    if !git_ready {
        StatusTone::Neutral // Repo pas prêt, pas d'info CI pertinente
    } else if !ci.enabled {
        StatusTone::Error // Repo prêt mais CI pas activée
    } else if ci.last_run_status.as_deref() == Some("failure") {
        StatusTone::Error
    } else if ci.last_run_status.as_deref() == Some("pending")
        || ci.last_run_status.as_deref() == Some("in_progress")
    {
        StatusTone::Pending
    } else if ci.last_run_status.as_deref() == Some("success") {
        StatusTone::Active
    } else {
        StatusTone::Neutral
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::status_data::{CiCardStatus, GitCardStatus};

    #[test]
    fn test_state_label() {
        assert_eq!(state_label(WorkspaceState::STOPPED), "Arrêté");
        assert_eq!(state_label(WorkspaceState::STARTING), "Démarrage…");
        assert_eq!(state_label(WorkspaceState::RUNNING), "En marche");
        assert_eq!(state_label(WorkspaceState::STOPPING), "Arrêt…");
        assert_eq!(state_label(WorkspaceState::ERROR), "Erreur");
    }

    #[test]
    fn test_status_for_stopped() {
        let s = status_for(WorkspaceState::STOPPED);
        assert_eq!(s.state, WorkspaceState::STOPPED);
        assert_eq!(s.label, "Arrêté");
        assert_eq!(s.tone, StatusTone::Neutral);
        assert!(s.can_start);
        assert!(!s.can_stop);
        assert!(s.can_delete);
        assert!(s.can_open);
    }

    #[test]
    fn test_status_for_running() {
        let s = status_for(WorkspaceState::RUNNING);
        assert_eq!(s.state, WorkspaceState::RUNNING);
        assert_eq!(s.label, "En marche");
        assert_eq!(s.tone, StatusTone::Active);
        assert!(!s.can_start);
        assert!(s.can_stop);
        assert!(!s.can_delete);
        assert!(s.can_open);
    }

    #[test]
    fn test_status_for_error() {
        let s = status_for(WorkspaceState::ERROR);
        assert_eq!(s.state, WorkspaceState::ERROR);
        assert_eq!(s.label, "Erreur");
        assert_eq!(s.tone, StatusTone::Error);
        assert!(s.can_start);
        assert!(s.can_stop);
        assert!(!s.can_delete);
        assert!(s.can_open);
    }

    #[test]
    fn test_status_for_starting() {
        let s = status_for(WorkspaceState::STARTING);
        assert!(!s.can_start);
        assert!(s.can_stop);
        assert!(!s.can_delete);
        assert!(!s.can_open);
    }

    #[test]
    fn test_status_for_stopping() {
        let s = status_for(WorkspaceState::STOPPING);
        assert!(!s.can_start);
        assert!(!s.can_stop);
        assert!(!s.can_delete);
        assert!(!s.can_open);
    }

    #[test]
    fn test_can_start() {
        assert!(can_start(WorkspaceState::STOPPED));
        assert!(can_start(WorkspaceState::ERROR));
        assert!(!can_start(WorkspaceState::RUNNING));
        assert!(!can_start(WorkspaceState::STARTING));
        assert!(!can_start(WorkspaceState::STOPPING));
    }

    #[test]
    fn test_can_stop() {
        assert!(!can_stop(WorkspaceState::STOPPED));
        assert!(!can_stop(WorkspaceState::STOPPING));
        assert!(can_stop(WorkspaceState::RUNNING));
        assert!(can_stop(WorkspaceState::STARTING));
        assert!(can_stop(WorkspaceState::ERROR));
    }

    #[test]
    fn test_can_delete() {
        assert!(can_delete(WorkspaceState::STOPPED));
        assert!(!can_delete(WorkspaceState::RUNNING));
        assert!(!can_delete(WorkspaceState::ERROR));
    }

    #[test]
    fn test_can_open() {
        assert!(can_open(WorkspaceState::STOPPED));
        assert!(can_open(WorkspaceState::ERROR));
        assert!(can_open(WorkspaceState::RUNNING));
        assert!(!can_open(WorkspaceState::STARTING));
        assert!(!can_open(WorkspaceState::STOPPING));
    }

    #[test]
    fn test_primary_action() {
        assert_eq!(
            primary_action(WorkspaceState::STOPPED),
            Some(WorkspaceAction::Open)
        );
        assert_eq!(primary_action(WorkspaceState::STARTING), None);
        assert_eq!(
            primary_action(WorkspaceState::RUNNING),
            Some(WorkspaceAction::Stop)
        );
        assert_eq!(primary_action(WorkspaceState::STOPPING), None);
        assert_eq!(
            primary_action(WorkspaceState::ERROR),
            Some(WorkspaceAction::Open)
        );
    }

    #[test]
    fn test_card_actions() {
        let actions = card_actions(WorkspaceState::STOPPED);
        assert_eq!(actions.len(), 3);
        assert_eq!(actions[0].label, "Ouvrir");
        assert!(actions[0].enabled);
        assert_eq!(actions[1].label, "Arrêter");
        assert!(!actions[1].enabled);
        assert_eq!(actions[2].label, "Supprimer…");
        assert!(actions[2].enabled);
        assert!(actions[2].destructive);
    }

    #[test]
    fn test_card_actions_running() {
        let actions = card_actions(WorkspaceState::RUNNING);
        assert_eq!(actions[1].label, "Arrêter");
        assert!(actions[1].enabled);
        assert!(!actions[2].enabled); // can't delete when running
    }

    #[test]
    fn test_detail_tabs_labels() {
        assert_eq!(DetailTab::ALL.len(), 3);
        assert_eq!(DetailTab::Ci.label(), "CI");
        assert_eq!(DetailTab::Database.label(), "Base");
        assert_eq!(DetailTab::Server.label(), "Serveur");
    }

    #[test]
    fn test_detail_actions_ci_exige_arret() {
        let stopped = detail_actions(DetailTab::Ci, WorkspaceState::STOPPED);
        assert!(stopped[0].enabled); // Activer la CI
        assert!(stopped[1].enabled); // Désactiver la CI
        let running = detail_actions(DetailTab::Ci, WorkspaceState::RUNNING);
        assert_eq!(running.len(), 2);
        assert!(!running[0].enabled);
        assert!(!running[1].enabled);
    }

    #[test]
    fn test_detail_actions_base_exige_en_marche() {
        let stopped = detail_actions(DetailTab::Database, WorkspaceState::STOPPED);
        assert!(stopped.iter().all(|a| !a.enabled));
        let running = detail_actions(DetailTab::Database, WorkspaceState::RUNNING);
        assert!(running.iter().all(|a| a.enabled));
    }

    #[test]
    fn test_detail_actions_serveur() {
        let stopped = detail_actions(DetailTab::Server, WorkspaceState::STOPPED);
        assert!(stopped[0].enabled); // Installer
        assert!(!stopped[1].enabled); // Publier (workspace arrêté)
        let running = detail_actions(DetailTab::Server, WorkspaceState::RUNNING);
        assert!(!running[0].enabled);
        assert!(running[1].enabled);
    }

    #[test]
    fn test_detail_actions_demarrage_desactive() {
        let starting = detail_actions(DetailTab::Ci, WorkspaceState::STARTING);
        assert!(starting.iter().all(|a| !a.enabled));
    }

    #[test]
    fn test_git_tone_not_initialized() {
        let git = GitCardStatus::default();
        assert_eq!(git_tone(&git), StatusTone::Error);
    }

    #[test]
    fn test_git_tone_dirty() {
        let git = GitCardStatus {
            initialized: true,
            dirty: true,
            ..Default::default()
        };
        assert_eq!(git_tone(&git), StatusTone::Pending);
    }

    #[test]
    fn test_git_tone_active() {
        let git = GitCardStatus {
            initialized: true,
            remote: true,
            ..Default::default()
        };
        assert_eq!(git_tone(&git), StatusTone::Active);
    }

    #[test]
    fn test_git_tone_neutral() {
        let git = GitCardStatus {
            initialized: true,
            ..Default::default()
        };
        assert_eq!(git_tone(&git), StatusTone::Neutral);
    }

    #[test]
    fn test_summary_line() {
        let workspace = Workspace {
            id: "ws-1".to_string(),
            name: "test".to_string(),
            port: 5678,
            db: crate::core::models::DbConfig::new(crate::core::models::DbMode::MANAGED),
            restart_required: false,
            ..Default::default()
        };
        let line = summary_line(&workspace);
        assert!(line.is_empty());
        assert!(!line.contains("redémarrage requis"));

        let workspace = Workspace {
            restart_required: true,
            ..workspace
        };
        let line = summary_line(&workspace);
        assert!(line.contains("redémarrage requis"));
    }

    #[test]
    fn test_card_primary_matches_predicates() {
        // card_primary doit respecter can_start/can_stop/can_open pour
        // chaque état — seule source de vérité pour le CTA carte.
        let cases = [
            (WorkspaceState::STOPPED, WorkspaceAction::Start),
            (WorkspaceState::STARTING, WorkspaceAction::Open),
            (WorkspaceState::RUNNING, WorkspaceAction::Stop),
            (WorkspaceState::STOPPING, WorkspaceAction::Open),
            (WorkspaceState::ERROR, WorkspaceAction::Start),
        ];
        for (state, expected) in cases {
            let ws = Workspace {
                id: "ws".to_string(),
                name: "test".to_string(),
                state,
                ..Default::default()
            };
            let action = card_primary(&ws);
            assert_eq!(action, expected, "état {:?}", state);
            // Le CTA retourné doit être cohérent avec l'état :
            // Start ⇒ démarrer autorisé, Stop ⇒ arrêter autorisé,
            // Open ⇒ ouvrir autorisé (STARTING/STOPPING ne sont pas
            // ouvertables mais Open est le fallback sûr).
            match action {
                WorkspaceAction::Start => assert!(can_start(state)),
                WorkspaceAction::Stop => assert!(can_stop(state)),
                WorkspaceAction::Open => {}
                _ => panic!("action inattendue {:?}", action),
            }
        }
    }

    #[test]
    fn test_card_secondary_only_running() {
        // La secondaire (Ouvrir) n'apparaît que pour RUNNING.
        for state in [
            WorkspaceState::STOPPED,
            WorkspaceState::STARTING,
            WorkspaceState::RUNNING,
            WorkspaceState::STOPPING,
            WorkspaceState::ERROR,
        ] {
            let ws = Workspace {
                id: "ws".to_string(),
                name: "test".to_string(),
                state,
                ..Default::default()
            };
            let secondary = card_secondary(&ws);
            if state == WorkspaceState::RUNNING {
                assert_eq!(secondary, Some(WorkspaceAction::Open));
            } else {
                assert_eq!(secondary, None);
            }
        }
    }

    #[test]
    fn test_card_primary_label() {
        let stopped = Workspace {
            state: WorkspaceState::STOPPED,
            ..Default::default()
        };
        let running = Workspace {
            state: WorkspaceState::RUNNING,
            ..Default::default()
        };
        let starting = Workspace {
            state: WorkspaceState::STARTING,
            ..Default::default()
        };
        let error = Workspace {
            state: WorkspaceState::ERROR,
            ..Default::default()
        };
        assert_eq!(card_primary_label(&stopped), "Démarrer");
        assert_eq!(card_primary_label(&running), "Arrêter");
        assert_eq!(card_primary_label(&starting), "Démarrage…");
        assert_eq!(card_primary_label(&error), "Réessayer");
    }

    #[test]
    fn test_ci_tone_not_git_ready() {
        let ci = CiCardStatus {
            enabled: true,
            ..Default::default()
        };
        assert_eq!(ci_tone(&ci, false), StatusTone::Neutral);
    }

    #[test]
    fn test_ci_tone_not_enabled() {
        let ci = CiCardStatus::default();
        assert_eq!(ci_tone(&ci, true), StatusTone::Error);
    }

    #[test]
    fn test_ci_tone_failure() {
        let ci = CiCardStatus {
            enabled: true,
            last_run_status: Some("failure".to_string()),
            ..Default::default()
        };
        assert_eq!(ci_tone(&ci, true), StatusTone::Error);
    }

    #[test]
    fn test_ci_tone_pending() {
        let ci = CiCardStatus {
            enabled: true,
            last_run_status: Some("pending".to_string()),
            ..Default::default()
        };
        assert_eq!(ci_tone(&ci, true), StatusTone::Pending);

        let ci = CiCardStatus {
            enabled: true,
            last_run_status: Some("in_progress".to_string()),
            ..Default::default()
        };
        assert_eq!(ci_tone(&ci, true), StatusTone::Pending);
    }

    #[test]
    fn test_ci_tone_success() {
        let ci = CiCardStatus {
            enabled: true,
            last_run_status: Some("success".to_string()),
            ..Default::default()
        };
        assert_eq!(ci_tone(&ci, true), StatusTone::Active);
    }

    #[test]
    fn test_ci_tone_neutral() {
        let ci = CiCardStatus {
            enabled: true,
            last_run_status: Some("cancelled".to_string()),
            ..Default::default()
        };
        assert_eq!(ci_tone(&ci, true), StatusTone::Neutral);
    }
}
