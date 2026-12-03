//! Fiche détaillée d'un workspace : quatre onglets Git / CI / Base / Serveur.
//!
//! La vue ne décide pas des actions : elle rend [`status::detail_actions`] pour
//! l'onglet courant et l'état du workspace. Les effets (git, CI, migrations,
//! serveur) sont exécutés par `app`, qui reste seul à parler au manager.

use iced::widget::{Space, button, column, row, text};
use iced::{Element, Length};

use crate::app::Message;
use crate::core::models::WorkspaceState;
use crate::ui::components;
use crate::ui::theme::{self, FontSize, Spacing};
use crate::workspaces::status::{self, DetailTab, WorkspaceAction};
use crate::workspaces::status_data::{CiStatus, DbStatus, GitStatus, ServerStatus};

/// État de l'écran de détail.
#[derive(Debug, Clone)]
pub struct State {
    /// Workspace affiché (None tant qu'aucun n'est sélectionné).
    pub workspace_id: Option<String>,
    /// Nom affiché en titre.
    pub workspace_name: String,
    /// État de cycle de vie, pour activer/désactiver les actions.
    pub status: WorkspaceState,
    /// Onglet courant.
    pub tab: DetailTab,
    /// Statut Git.
    pub git: GitStatus,
    /// Statut CI.
    pub ci: CiStatus,
    /// Statut base de données.
    pub db: DbStatus,
    /// Statut serveur.
    pub server: ServerStatus,
}

impl Default for State {
    fn default() -> Self {
        Self {
            workspace_id: None,
            workspace_name: String::new(),
            status: WorkspaceState::STOPPED,
            tab: DetailTab::Ci,
            git: GitStatus::default(),
            ci: CiStatus::default(),
            db: DbStatus::default(),
            server: ServerStatus::default(),
        }
    }
}

/// Messages de la fiche détaillée.
#[derive(Debug, Clone)]
pub enum WorkspaceDetailMessage {
    /// Changer d'onglet.
    SelectTab(DetailTab),
    /// Demander une action de l'onglet courant.
    Action(WorkspaceAction),
    /// Revenir à la liste.
    Back,
    /// Demander le renommage du workspace affiché.
    Rename,
    /// Demander la suppression du workspace affiché.
    Delete,
}

/// Pur : seul l'onglet change ici ; les actions sont routées par `app`.
pub fn update(state: &mut State, message: &WorkspaceDetailMessage) {
    if let WorkspaceDetailMessage::SelectTab(tab) = message {
        state.tab = *tab;
    }
}

fn show(value: &Option<String>) -> String {
    value.clone().unwrap_or_else(|| "—".to_string())
}

fn show_bool(value: Option<bool>) -> String {
    match value {
        Some(true) => "oui".to_string(),
        Some(false) => "non".to_string(),
        None => "—".to_string(),
    }
}

fn show_i32(value: Option<i32>) -> String {
    value
        .map(|v| v.to_string())
        .unwrap_or_else(|| "—".to_string())
}

fn show_usize(value: Option<usize>) -> String {
    value
        .map(|v| v.to_string())
        .unwrap_or_else(|| "—".to_string())
}

/// Une ligne « libellé : valeur » de la fiche.
fn field<'a>(label: &'a str, value: String) -> Element<'a, Message> {
    row![
        text(label)
            .size(FontSize::SM)
            .style(theme::muted_text)
            .width(Length::Fixed(180.0)),
        text(value).size(FontSize::SM),
    ]
    .spacing(Spacing::SM)
    .into()
}

/// Corps de l'onglet courant.
fn body<'a>(state: &'a State) -> Element<'a, Message> {
    match state.tab {
        DetailTab::Ci => column![
            field("Activée", show_bool(state.ci.enabled)),
            field("Fichier de workflow", show(&state.ci.workflow_file)),
            field(
                "Pipelines sélectionnés",
                show_usize(state.ci.selected_count)
            ),
            field("Dernière exécution", show(&state.ci.last_run_status)),
            field("Date de la dernière exécution", show(&state.ci.last_run_at)),
        ]
        .spacing(Spacing::XS)
        .into(),
        DetailTab::Database => column![
            field("Mode", show(&state.db.mode)),
            field("Version du schéma", show(&state.db.schema_version)),
            field(
                "Migrations en attente",
                show_i32(state.db.pending_migrations)
            ),
            field("Dernière migration", show(&state.db.last_migration)),
        ]
        .spacing(Spacing::XS)
        .into(),
        DetailTab::Server => column![
            field("URL", show(&state.server.url)),
            field("Joignable", show_bool(state.server.reachable)),
            field("Dernier déploiement", show(&state.server.last_deploy)),
            field("Dernière exécution", show(&state.server.last_execution)),
            field("Dernière erreur", show(&state.server.last_error)),
        ]
        .spacing(Spacing::XS)
        .into(),
    }
}

/// Vue de la fiche détaillée.
pub fn view(state: &State) -> Element<'_, Message> {
    let title = if state.workspace_name.is_empty() {
        "Workspace".to_string()
    } else {
        state.workspace_name.clone()
    };
    let status_label = status::state_label(state.status);

    let back = button(text("← Retour").size(FontSize::MD))
        .on_press(Message::WorkspaceDetail(WorkspaceDetailMessage::Back))
        .padding([Spacing::SM, Spacing::MD])
        .style(theme::ghost_button);

    let heading = row![
        back,
        Space::new().width(Length::Fill),
        text(status_label)
            .size(FontSize::SM)
            .style(theme::muted_text),
        components::button::action::<Message>(
            "Renommer",
            Message::WorkspaceDetail(WorkspaceDetailMessage::Rename),
            components::button::ButtonKind::Bare,
        ),
        components::button::danger::<Message>(
            "Supprimer",
            Message::WorkspaceDetail(WorkspaceDetailMessage::Delete),
        ),
    ]
    .align_y(iced::alignment::Vertical::Center)
    .spacing(Spacing::SM);

    let mut tabs = row![].spacing(Spacing::SM);
    for tab in DetailTab::ALL {
        let selected = state.tab == tab;
        tabs = tabs.push(
            button(text(tab.label()).size(FontSize::MD))
                .padding([Spacing::SM, Spacing::LG])
                .style(if selected {
                    theme::primary_button
                } else {
                    theme::ghost_button
                })
                .on_press(Message::WorkspaceDetail(WorkspaceDetailMessage::SelectTab(
                    tab,
                ))),
        );
    }

    let mut actions = row![].spacing(Spacing::SM);
    for action in status::detail_actions(state.tab, state.status) {
        let mut widget = button(text(action.label.clone()).size(FontSize::MD))
            .padding([Spacing::SM + 3.0, FontSize::BASE])
            .style(if action.destructive {
                theme::danger_button
            } else if action.enabled {
                theme::primary_button
            } else {
                theme::ghost_button
            });
        if action.enabled {
            widget = widget.on_press(Message::WorkspaceDetail(WorkspaceDetailMessage::Action(
                action.action,
            )));
        }
        actions = actions.push(widget);
    }

    column![
        heading,
        text(title).size(FontSize::DISPLAY),
        tabs,
        components::card::<Message>(body(state)),
        actions,
    ]
    .spacing(Spacing::LG)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_onglet_ci() {
        let state = State::default();
        assert_eq!(state.tab, DetailTab::Ci);
        assert!(state.workspace_id.is_none());
    }

    #[test]
    fn test_update_change_onglet() {
        let mut state = State::default();
        update(
            &mut state,
            &WorkspaceDetailMessage::SelectTab(DetailTab::Server),
        );
        assert_eq!(state.tab, DetailTab::Server);
    }

    #[test]
    fn test_update_action_est_pure() {
        let mut state = State::default();
        let tab = state.tab;
        update(
            &mut state,
            &WorkspaceDetailMessage::Action(WorkspaceAction::SyncGit),
        );
        assert_eq!(state.tab, tab);
    }

    #[test]
    fn test_show_helpers() {
        assert_eq!(show(&None), "—");
        assert_eq!(show(&Some("dev".to_string())), "dev");
        assert_eq!(show_bool(Some(true)), "oui");
        assert_eq!(show_bool(Some(false)), "non");
        assert_eq!(show_bool(None), "—");
        assert_eq!(show_i32(Some(3)), "3");
        assert_eq!(show_usize(Some(2)), "2");
    }

    #[test]
    fn test_view_builds_for_each_tab() {
        for tab in DetailTab::ALL {
            let state = State {
                tab,
                ..Default::default()
            };
            let _ = view(&state);
        }
    }
}
