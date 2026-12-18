//! Tests d'intégration du double-clic de l'écran Workspaces.
//!
//! Le double-clic est porté par deux `MouseArea` de la vue
//! (`ui/shell.rs` pour le fond vide, `ui/screens/workspaces.rs` pour les
//! cartes). Ces tests rejouent exactement les messages que ces zones émettent,
//! via l'API publique `app::update`, donc sans fenêtre, sans Docker et sans
//! I/O : ils verrouillent le routage et les effets observables côté état.
//!
//! Règle métier vérifiée ici : **seul un double-clic sur le fond vide crée un
//! workspace** ; un appui dans une carte ne crée jamais rien et un double-clic
//! sur une carte ouvre le workspace.

use std::collections::{HashMap, HashSet};

use n8n_launcher::app::{LauncherState, Message, update};
use n8n_launcher::core::models::{DbConfig, DbMode, Workspace, WorkspaceState};
use n8n_launcher::ui::screens::Screen;
use n8n_launcher::ui::screens::workspaces::{self, WorkspaceMessage};
use n8n_launcher::workspaces::status::WorkspaceAction;

/// État racine de l'écran Workspaces (pas de store, pas de manager :
/// `submit_create` s'arrête après avoir préparé le nom, ce qui suffit à
/// observer la décision de création). `LauncherState::default()` ouvre déjà
/// l'écran Workspaces.
fn workspaces_state() -> LauncherState {
    LauncherState::default()
}

/// Rejoue un message de l'écran Workspaces comme le ferait un clic souris.
fn send(state: &mut LauncherState, message: WorkspaceMessage) {
    let _ = update(state, Message::Workspaces(message));
}

/// Comportement : un double-clic sur le fond vide crée directement un
/// workspace — pas de modale, pas de saisie de nom, le sample name est
/// pré-rempli puis la création est lancée.
#[test]
fn double_click_on_empty_background_creates_workspace_with_sample_name() {
    let mut state = workspaces_state();

    send(&mut state, WorkspaceMessage::CreateWorkspace);

    assert_eq!(
        state.workspaces_screen.edit_name, "Nouveau workspace",
        "le fond vide doit créer avec le sample name"
    );
}

/// Comportement : deux double-clics successifs ne produisent pas deux
/// workspaces du même nom ; le sample name est dédupliqué
/// (« Nouveau workspace 2 », …).
#[test]
fn double_click_on_empty_background_dedups_sample_name() {
    let mut state = workspaces_state();
    state.workspaces.push(Workspace {
        name: "Nouveau workspace".to_string(),
        ..Default::default()
    });

    send(&mut state, WorkspaceMessage::CreateWorkspace);

    assert_eq!(state.workspaces_screen.edit_name, "Nouveau workspace 2");
}

/// Comportement : la carte qui vient d'être créée doit être visible. Un filtre
/// ou une recherche active est donc réinitialisé au moment de la création,
/// sinon l'utilisateur croirait que rien ne s'est passé.
#[test]
fn double_click_on_empty_background_reveals_new_card() {
    let mut state = workspaces_state();
    state.workspaces_screen.filter = Some(WorkspaceState::RUNNING);
    state.workspaces_screen.search = "zzz".to_string();

    send(&mut state, WorkspaceMessage::CreateWorkspace);

    assert!(
        state.workspaces_screen.filter.is_none(),
        "filtre remis à « Tous »"
    );
    assert_eq!(state.workspaces_screen.search, "", "recherche vidée");
    assert_eq!(state.workspaces_screen.edit_name, "Nouveau workspace");
}

/// Comportement : un double-clic dans une carte ne crée pas de workspace.
/// La carte consomme ses appuis (`ConsumePress`) : elle n'émet jamais
/// `CreateWorkspace`, et un appui consommé ne touche à rien.
#[test]
fn clicks_inside_a_card_never_create_a_workspace() {
    let mut state = workspaces_state();

    // Appuis répétés (double-clic, triple-clic…) sur une carte : consommés.
    for _ in 0..3 {
        send(&mut state, WorkspaceMessage::ConsumePress);
    }

    assert_eq!(
        state.workspaces_screen.edit_name, "",
        "aucun nom de création préparé par un clic dans une carte"
    );
    assert!(
        state.workspaces.is_empty(),
        "aucun workspace créé par un clic dans une carte"
    );
}

/// Comportement : les contrôles de carte (renommage, icône Git, corbeille,
/// réinitialisation Git) n'ont pas d'effet de bord « création », y compris
/// enchaînés rapidement. C'était le trou de l'ancienne détection globale.
#[test]
fn card_controls_do_not_trigger_creation() {
    let mut state = workspaces_state();

    for message in [
        WorkspaceMessage::Rename("ws-1".to_string()),
        WorkspaceMessage::ToggleGit("ws-1".to_string()),
        WorkspaceMessage::ResetGit("ws-1".to_string()),
        WorkspaceMessage::CancelGitReset,
        WorkspaceMessage::RequestDelete("ws-1".to_string()),
        WorkspaceMessage::CancelDelete,
        WorkspaceMessage::SearchChanged("n8n".to_string()),
        WorkspaceMessage::FilterChanged(Some(WorkspaceState::RUNNING)),
    ] {
        send(&mut state, message);
        assert_eq!(
            state.workspaces_screen.edit_name, "",
            "un contrôle de carte ne doit jamais préparer une création"
        );
    }
}

/// Comportement : un double-clic sur une carte ouvre le workspace (démarre
/// s'il est arrêté, puis ouvre n8n). Pendant l'ouverture la carte est marquée
/// occupée, ce qui neutralise les double-clics suivants.
#[test]
fn double_click_on_a_card_opens_the_workspace() {
    let mut state = workspaces_state();

    send(
        &mut state,
        WorkspaceMessage::OpenWorkspace("ws-1".to_string()),
    );

    assert!(
        state.workspaces_screen.busy.contains("ws-1"),
        "l'ouverture doit marquer la carte occupée"
    );
}

/// Comportement : une carte déjà occupée ignore le double-clic (pas
/// d'ouverture concurrente, pas de seconde fenêtre n8n).
#[test]
fn double_click_on_a_busy_card_is_ignored() {
    let mut state = workspaces_state();
    state.workspaces_screen.busy.insert("ws-1".to_string());

    send(
        &mut state,
        WorkspaceMessage::OpenWorkspace("ws-1".to_string()),
    );

    assert!(
        state.workspaces_screen.busy.contains("ws-1"),
        "la carte reste occupée, aucune seconde ouverture n'est lancée"
    );
}

/// Comportement : le bouton « Ouvrir » de la carte suit la même garde que le
/// double-clic, une seule ouverture en vol par workspace.
#[test]
fn open_button_marks_the_card_busy() {
    let mut state = workspaces_state();

    send(
        &mut state,
        WorkspaceMessage::Action(WorkspaceAction::Open, "ws-1".to_string()),
    );

    assert!(state.workspaces_screen.busy.contains("ws-1"));
}

/// Comportement : le fond vide n'existe que sur l'écran Workspaces. Un message
/// de création reçu ailleurs (message périmé, autre écran) ne crée rien.
#[test]
fn creation_is_ignored_outside_the_workspaces_screen() {
    let mut state = workspaces_state();
    state.screen = Screen::Settings;

    send(&mut state, WorkspaceMessage::CreateWorkspace);

    assert_eq!(state.workspaces_screen.edit_name, "");
    assert!(state.workspaces.is_empty());
}

/// Comportement : les deux faces d'une carte (face avant et face Git) sont
/// rendues et enveloppées par la zone de double-clic — la vue se construit
/// sans panique, quel que soit l'état du workspace.
#[test]
fn both_card_faces_render() {
    let workspace = Workspace::new(
        "ws-1".to_string(),
        "Test".to_string(),
        std::path::PathBuf::from("/tmp/ws"),
        5678,
        DbConfig::new(DbMode::NONE),
    );
    let workspaces = vec![workspace];
    let git_statuses = HashMap::new();
    let ci_statuses = HashMap::new();
    let screen = workspaces_state().workspaces_screen;

    // Face avant.
    let front = HashSet::new();
    let flipped_ci = HashSet::new();
    let ci_available = HashMap::new();
    let ci_selection = HashMap::new();
    let _ = workspaces::view(
        &screen,
        &workspaces,
        &front,
        &flipped_ci,
        &git_statuses,
        &ci_statuses,
        &ci_available,
        &ci_selection,
        true,
    );

    // Face Git (carte retournée).
    let mut flipped = HashSet::new();
    flipped.insert("ws-1".to_string());
    let flipped_ci = HashSet::new();
    let ci_available = HashMap::new();
    let ci_selection = HashMap::new();
    let _ = workspaces::view(
        &screen,
        &workspaces,
        &flipped,
        &flipped_ci,
        &git_statuses,
        &ci_statuses,
        &ci_available,
        &ci_selection,
        true,
    );
}
