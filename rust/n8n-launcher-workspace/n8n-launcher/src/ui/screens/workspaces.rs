//! Écran **Workspaces** : recherche, filtres, grille responsive, modales.
//!
//! Découplage total : la vue n'appelle ni manager, ni disque, ni réseau ;
//! la sélection/filtrage pur est ici, les effets sont émis en `Message`.

use iced::widget::{button, column, container, row, text, Space};
use iced::{Element, Length};

use crate::app::Message;
use crate::core::models::{DbMode, Workspace, WorkspaceState};
use crate::ui::components;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, FontSize, Spacing};
use crate::workspaces::status::{self, WorkspaceAction};

/// État propre à l'écran Workspaces.
#[derive(Debug, Clone, Default)]
pub struct State {
    /// Texte de recherche.
    pub search: String,
    /// Filtre d'état.
    pub filter: Option<WorkspaceState>,
    /// Ids en cours d'opération.
    pub busy: std::collections::HashSet<String>,
    /// Suppression en attente de confirmation.
    pub pending_delete: Option<String>,
    /// Modale création ouverte.
    pub show_create: bool,
    /// Création en cours.
    pub creating: bool,
    /// Opération réversible en attente d'annulation (action, id, état avant).
    pub last_reversible_op: Option<(WorkspaceAction, String, WorkspaceState)>,
    /// Formulaire de création.
    pub create_name: String,
    /// Port de création.
    pub create_port: String,
    /// Dossier de création.
    pub create_dir: String,
    /// Base Postgres managée.
    pub create_managed: bool,
    /// Dernier port utilisé (pré-remplissage intelligent).
    pub last_port: String,
    /// Dernier dossier utilisé (pré-remplissage intelligent).
    pub last_dir: String,
    /// Dernière option Postgres (pré-remplissage intelligent).
    pub last_managed: bool,
}

impl State {
    /// Nouveau formulaire de création.
    pub fn reset_create(&mut self) {
        self.create_name.clear();
        self.create_port.clear();
        self.create_dir.clear();
        self.create_managed = true;
    }
}

/// Messages de l'écran Workspaces.
#[derive(Debug, Clone)]
pub enum WorkspaceMessage {
    /// Recherche modifiée.
    SearchChanged(String),
    /// Filtre modifié.
    FilterChanged(Option<WorkspaceState>),
    /// Ouvrir la modale création.
    NewWorkspace,
    /// Annuler la création.
    CancelCreate,
    /// Nom modifié.
    CreateNameChanged(String),
    /// Port modifié.
    CreatePortChanged(String),
    /// Dossier modifié.
    CreateDirChanged(String),
    /// Postgres managé modifié.
    CreateManagedChanged(bool),
    /// Soumettre la création.
    SubmitCreate,
    /// Demander la suppression.
    RequestDelete(String),
    /// Annuler la suppression.
    CancelDelete,
    /// Confirmer la suppression.
    ConfirmDelete(String),
    /// Ouvrir / arrêter.
    Action(WorkspaceAction, String),
    /// Annuler la dernière opération réversible (stop/start).
    UndoWorkspaceOp,
}

/// Applique un message local (les effets longs sont gérés par `app`).
pub fn update(state: &mut State, message: &WorkspaceMessage) {
    match message {
        WorkspaceMessage::SearchChanged(v) => state.search = v.clone(),
        WorkspaceMessage::FilterChanged(f) => state.filter = *f,
        WorkspaceMessage::NewWorkspace => {
            state.show_create = true;
            state.reset_create();
            // Pré-remplissage intelligent avec les derniers choix.
            if state.create_port.is_empty() && !state.last_port.is_empty() {
                state.create_port = state.last_port.clone();
            }
            if state.create_dir.is_empty() && !state.last_dir.is_empty() {
                state.create_dir = state.last_dir.clone();
            }
            state.create_managed = state.last_managed;
        }
        WorkspaceMessage::CancelCreate => {
            state.show_create = false;
            state.creating = false;
        }
        WorkspaceMessage::CreateNameChanged(v) => state.create_name = v.clone(),
        WorkspaceMessage::CreatePortChanged(v) => state.create_port = v.clone(),
        WorkspaceMessage::CreateDirChanged(v) => state.create_dir = v.clone(),
        WorkspaceMessage::CreateManagedChanged(v) => state.create_managed = *v,
        WorkspaceMessage::SubmitCreate => {}
        WorkspaceMessage::RequestDelete(id) => state.pending_delete = Some(id.clone()),
        WorkspaceMessage::CancelDelete => state.pending_delete = None,
        WorkspaceMessage::ConfirmDelete(_) => state.pending_delete = None,
        WorkspaceMessage::Action(_, _) => {}
        WorkspaceMessage::UndoWorkspaceOp => {
            state.last_reversible_op = None;
        }
    }
}

/// Workspaces filtrés (recherche + état). Pur, testé, hors `view`.
pub fn visible_workspaces<'a>(state: &'a State, workspaces: &'a [Workspace]) -> Vec<&'a Workspace> {
    let needle = state.search.trim().to_lowercase();
    workspaces
        .iter()
        .filter(|ws| state.filter.is_none_or(|filter| ws.state == filter))
        .filter(|ws| {
            needle.is_empty()
                || ws.name.to_lowercase().contains(&needle)
                || ws.id.to_lowercase().contains(&needle)
        })
        .collect()
}

/// Compteurs dérivés. Pur, hors `view`.
pub fn counts(workspaces: &[Workspace]) -> (usize, usize, usize, usize) {
    let total = workspaces.len();
    let running = workspaces.iter().filter(|w| w.state == WorkspaceState::RUNNING).count();
    let stopped = workspaces.iter().filter(|w| w.state == WorkspaceState::STOPPED).count();
    let errors = workspaces.iter().filter(|w| w.state == WorkspaceState::ERROR).count();
    (total, running, stopped, errors)
}

/// Filtres proposés.
pub const FILTERS: [(&str, Option<WorkspaceState>); 5] = [
    ("Tous", None),
    ("Arrêtés", Some(WorkspaceState::STOPPED)),
    ("En marche", Some(WorkspaceState::RUNNING)),
    ("Démarrage", Some(WorkspaceState::STARTING)),
    ("Erreurs", Some(WorkspaceState::ERROR)),
];

/// Vue de l'écran Workspaces.
pub fn view<'a>(
    state: &'a State,
    workspaces: &'a [Workspace],
    busy: &'a std::collections::HashSet<String>,
    pending_delete: Option<(&'a str, &'a str)>,
) -> Element<'a, Message> {
    let mut page = column![].spacing(Spacing::LG);

    // Barre de recherche + filtres.
    let search = row![
        components::icon::<Message>(Icon::Search, FontSize::BASE, theme::MUTED),
        components::input::input("Rechercher un workspace…", &state.search, |s| {
            Message::Workspaces(WorkspaceMessage::SearchChanged(s))
        })
        .width(Length::Fixed(300.0))
        .id(crate::ui::ids::wid(crate::ui::ids::SEARCH_WORKSPACES)),
    ]
    .spacing(Spacing::SM)
    .align_y(iced::alignment::Vertical::Center);

    let mut filters = row![search].spacing(Spacing::SM).align_y(iced::alignment::Vertical::Center);
    let filter_ids: &[&str] = &[
        crate::ui::ids::FILTER_ALL,
        crate::ui::ids::FILTER_STOPPED,
        crate::ui::ids::FILTER_RUNNING,
        crate::ui::ids::FILTER_STARTING,
        crate::ui::ids::FILTER_ERROR,
    ];
    for ((label, state_filter), filter_id) in FILTERS.iter().zip(filter_ids.iter()) {
        let active = state.filter == *state_filter;
        let btn = button(text(*label).size(FontSize::SM - 1.0))
            .on_press(Message::Workspaces(WorkspaceMessage::FilterChanged(*state_filter)))
            .padding([Spacing::SM - 1.0, Spacing::MD])
            .style(components::button::filter_style(active));
        filters = filters.push(container(btn).id(*filter_id));
    }
    page = page.push(filters);

    // Compteurs.
    let (total, running, stopped, errors) = counts(workspaces);
    page = page.push(
        row![
            components::stat_tile::<Message>("Total", total, theme::ACCENT),
            components::stat_tile::<Message>("En marche", running, theme::SUCCESS),
            components::stat_tile::<Message>("Arrêtés", stopped, theme::NEUTRAL),
            components::stat_tile::<Message>("Erreurs", errors, theme::DANGER),
        ]
        .spacing(Spacing::MD - 2.0),
    );

    // Grille responsive.
    let visible = visible_workspaces(state, workspaces);
    if visible.is_empty() {
        if workspaces.is_empty() {
            page = page.push(components::empty_state::<Message>(
                "Aucun workspace pour le moment",
                "Démarrez votre première instance n8n en un clic.",
                Some((
                    "Créer un workspace",
                    Message::Workspaces(WorkspaceMessage::NewWorkspace),
                )),
            ));
        } else {
            page = page.push(components::empty_state::<Message>(
                "Aucun résultat",
                "Essayez un autre terme de recherche ou un autre filtre.",
                Some((
                    "Réinitialiser",
                    Message::Workspaces(WorkspaceMessage::SearchChanged("".to_string())),
                )),
            ));
        }
    } else {
        let cards: Vec<WorkspaceCard<'a>> = visible.iter().map(|ws| WorkspaceCard { ws: *ws, busy }).collect();
        page = page.push(grid(cards));
    }

    let _ = pending_delete; // modale gérée par `overlay`, hors scrollable
    page.into()
}

/// Modale à empiler hors scrollable (sur un `stack`), si présente.
pub fn overlay<'a>(
    state: &'a State,
    workspaces: &'a [Workspace],
    pending_delete: Option<(&'a str, &'a str)>,
) -> Option<Element<'a, Message>> {
    if let Some((id, name)) = pending_delete {
        return Some(delete_modal(id, name));
    }
    if state.show_create {
        return Some(create_modal(state));
    }
    let _ = workspaces;
    None
}

struct WorkspaceCard<'a> {
    ws: &'a Workspace,
    busy: &'a std::collections::HashSet<String>,
}

/// Grille responsive.
fn grid<'a>(cards: Vec<WorkspaceCard<'a>>) -> Element<'a, Message> {
    iced::widget::responsive(move |size: iced::Size| {
        let cols = if size.width < theme::Breakpoint::SINGLE_COLUMN {
            1
        } else if size.width < theme::Breakpoint::TRIPLE_COLUMN {
            2
        } else {
            3
        };
        let mut rows: Vec<Element<'a, Message>> = Vec::new();
        let mut i = 0;
        while i < cards.len() {
            let end = (i + cols).min(cards.len());
            let mut r = row![].spacing(Spacing::LG);
            for c in &cards[i..end] {
                r = r.push(card_view(c.ws, c.busy));
            }
            for _ in (end - i)..cols {
                r = r.push(Space::new().width(Length::Fill));
            }
            rows.push(r.into());
            i = end;
        }
        column(rows).spacing(Spacing::LG).into()
    })
    .height(Length::Shrink)
    .into()
}

/// Carte workspace.
fn card_view<'a>(ws: &'a Workspace, busy_set: &std::collections::HashSet<String>) -> Element<'a, Message> {
    let info = status::status_for(ws.state);
    let busy = busy_set.contains(&ws.id);

    // Action primaire : bouton état bien visible (ghost) quand une action est disponible.
    let status_pill: Element<'a, Message> = match status::primary_action(ws.state) {
        Some(action) if !busy => button(
            text(info.label.clone()).size(FontSize::SM - 1.0),
        )
        .on_press(action_message(action, &ws.id))
        .style(components::button::ButtonKind::Ghost.style_fn())
        .into(),
        _ => components::pill::<Message>(info.label.clone(), info.tone),
    };

    let title = column![
        row![
            text(ws.name.clone()).size(FontSize::LG),
            Space::new().width(Length::Fill),
            status_pill,
        ]
        .spacing(Spacing::MD - 2.0)
        .align_y(iced::alignment::Vertical::Center),
        text(status::summary_line(ws)).size(FontSize::SM - 1.0).style(theme::muted_text),
    ]
    .spacing(Spacing::SM - 2.0);

    let badges = row![
        components::badge::<Message>(Icon::Database, "Postgres managé", ws.db.mode == DbMode::MANAGED),
        components::badge::<Message>(Icon::Git, "Git", ws.git.enabled),
        components::badge::<Message>(Icon::Update, "CI", ws.git.ci_enabled),
        components::badge::<Message>(Icon::External, "Serveur", ws.server.enabled),
    ]
    .spacing(Spacing::SM - 2.0);

    // Lien / état opération.
    let url = format!("http://localhost:{}", ws.port);
    let link: Element<'a, Message> = if busy {
        row![
            components::icon::<Message>(Icon::Clock, FontSize::BASE - 1.0, theme::WARNING),
            text("Opération en cours…").size(FontSize::SM - 1.0).style(theme::colored_text(theme::WARNING)),
        ]
        .spacing(Spacing::SM - 2.0)
        .into()
    } else {
        button(
            row![
                components::icon::<Message>(Icon::External, FontSize::MD - 1.0, theme::ACCENT),
                text(url).size(FontSize::SM - 1.0).style(theme::colored_text(theme::ACCENT)),
            ]
            .spacing(Spacing::SM - 2.0),
        )
        .on_press(Message::OpenUrl(format!("http://localhost:{}", ws.port)))
        .style(components::button::bare_button)
        .into()
    };

    // Actions.
    let mut actions: Vec<Element<'a, Message>> = Vec::new();
    for card_action in status::card_actions(ws.state) {
        let enabled = card_action.enabled && !busy;
        let (glyph, color) = match card_action.action {
            WorkspaceAction::Open => (Icon::Play, theme::SUCCESS),
            WorkspaceAction::Stop => (Icon::Stop, theme::WARNING),
            WorkspaceAction::Delete => (Icon::Trash, theme::DANGER),
        };
        let kind = card_action.destructive;
        let style = if kind { components::button::ButtonKind::Danger } else { components::button::ButtonKind::Ghost };
        let label = card_action.label.clone();
        let msg = action_message(card_action.action, &ws.id);
        let mut b = button(
            row![
                components::icon::<Message>(glyph, FontSize::MD - 1.0, color),
                text(label).size(FontSize::SM - 1.0),
            ]
            .spacing(Spacing::SM - 2.0),
        )
        .padding([Spacing::SM - 1.0, Spacing::MD - 2.0]);
        b = b.on_press_maybe(if enabled { Some(msg) } else { None });
        b = match style {
            components::button::ButtonKind::Danger => b.style(theme::danger_button),
            _ => b.style(theme::ghost_button),
        };
        actions.push(b.into());
    }

    components::card::<Message>(column![title, badges, link, row(actions).spacing(Spacing::SM)].spacing(Spacing::LG - 2.0)).into()
}

fn action_message(action: WorkspaceAction, id: &str) -> Message {
    Message::Workspaces(WorkspaceMessage::Action(action, id.to_string()))
}

fn delete_modal<'a>(id: &'a str, name: &'a str) -> Element<'a, Message> {
    components::modal::<Message>(
        column![
            row![
                components::icon::<Message>(Icon::Warning, FontSize::TITLE - 4.0, theme::DANGER),
                text("Supprimer ce workspace ?").size(FontSize::XL),
            ]
            .spacing(Spacing::MD - 2.0),
            text(format!("« {name} » sera retiré du lanceur. Ses workflows exportés restent sur le disque."))
                .size(FontSize::MD)
                .style(theme::muted_text),
            Space::new().height(Spacing::SM),
            row![
                components::button::ghost::<Message>("Annuler", Message::Workspaces(WorkspaceMessage::CancelDelete)),
                components::button::danger::<Message>("Supprimer", Message::Workspaces(WorkspaceMessage::ConfirmDelete(id.to_string()))),
            ]
            .spacing(Spacing::MD - 2.0),
        ]
        .spacing(Spacing::LG - 2.0),
        theme::Modal::CONFIRM_WIDTH,
    )
}

fn create_modal<'a>(state: &'a State) -> Element<'a, Message> {
    components::modal::<Message>(
        column![
            row![
                components::icon::<Message>(Icon::Plus, FontSize::TITLE - 4.0, theme::ACCENT),
                text("Nouveau workspace").size(FontSize::XL),
            ]
            .spacing(Spacing::MD - 2.0),
            text("Nom").size(FontSize::SM - 1.0).style(theme::muted_text),
            components::input::input("Mon projet", &state.create_name, |v| {
                Message::Workspaces(WorkspaceMessage::CreateNameChanged(v))
            })
            .id(crate::ui::ids::wid(crate::ui::ids::CREATE_NAME)),
            text("Port n8n (par défaut 5678)").size(FontSize::SM - 1.0).style(theme::muted_text),
            components::input::input("5678", &state.create_port, |v| {
                Message::Workspaces(WorkspaceMessage::CreatePortChanged(v))
            })
            .id(crate::ui::ids::wid(crate::ui::ids::CREATE_PORT)),
            text("Dossier des workflows (optionnel)").size(FontSize::SM - 1.0).style(theme::muted_text),
            components::input::input("Laissé vide = dossier du lanceur", &state.create_dir, |v| {
                Message::Workspaces(WorkspaceMessage::CreateDirChanged(v))
            })
            .id(crate::ui::ids::wid(crate::ui::ids::CREATE_DIR)),
            iced::widget::checkbox(state.create_managed)
                .label("Base Postgres managée")
                .on_toggle(|v| Message::Workspaces(WorkspaceMessage::CreateManagedChanged(v)))
                .size(FontSize::BASE)
                .text_size(FontSize::SM),
            Space::new().height(Spacing::SM - 2.0),
            row![
                components::button::ghost::<Message>("Annuler", Message::Workspaces(WorkspaceMessage::CancelCreate)),
                create_submit(state),
            ]
            .spacing(Spacing::MD - 2.0)
            .align_y(iced::alignment::Vertical::Center)
            .height(iced::Length::Fixed(40.0)),
        ]
        .spacing(Spacing::MD - 2.0),
        theme::Modal::CREATE_WIDTH,
    )
}

fn create_submit<'a>(state: &'a State) -> iced::widget::Button<'a, Message> {
    let mut b = button(
        iced::widget::row![text(if state.creating { "Création…" } else { "Créer" }).size(FontSize::MD)]
            .spacing(Spacing::SM - 2.0)
            .align_y(iced::alignment::Vertical::Center),
    )
    .padding([Spacing::SM + 2.0, Spacing::LG])
    .style(theme::primary_button);
    b = b.on_press_maybe(if state.creating { None } else { Some(Message::Workspaces(WorkspaceMessage::SubmitCreate)) });
    b
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::models::{DbConfig, DbMode};

    fn workspace(id: &str, name: &str, state: WorkspaceState) -> Workspace {
        Workspace {
            id: id.to_string(),
            name: name.to_string(),
            db: DbConfig::new(DbMode::NONE),
            state,
            ..Default::default()
        }
    }

    #[test]
    fn test_visible_workspaces_filter_and_search() {
        let mut state = State::default();
        let workspaces = vec![
            workspace("ws-1", "Alpha", WorkspaceState::RUNNING),
            workspace("ws-2", "Beta", WorkspaceState::STOPPED),
        ];
        assert_eq!(visible_workspaces(&state, &workspaces).len(), 2);
        state.search = "alp".to_string();
        assert_eq!(visible_workspaces(&state, &workspaces).len(), 1);
        state.search.clear();
        state.filter = Some(WorkspaceState::STOPPED);
        let visible = visible_workspaces(&state, &workspaces);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, "ws-2");
    }

    #[test]
    fn test_counts() {
        let workspaces = vec![
            workspace("a", "a", WorkspaceState::RUNNING),
            workspace("b", "b", WorkspaceState::STOPPED),
            workspace("c", "c", WorkspaceState::ERROR),
            workspace("d", "d", WorkspaceState::STOPPED),
        ];
        assert_eq!(counts(&workspaces), (4, 1, 2, 1));
    }
}
