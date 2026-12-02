//! Écran **Workspaces** : recherche, filtres, grille responsive, modales.
//!
//! Découplage total : la vue n'appelle ni manager, ni disque, ni réseau ;
//! la sélection/filtrage pur est ici, les effets sont émis en `Message`.

use iced::widget::{Space, button, column, container, row, text};
use iced::{Element, Length};

use crate::app::Message;
use crate::core::models::{Workspace, WorkspaceState};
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
    /// Id du workspace dont le nom est édité en ligne (création sample ou renommage).
    pub renaming: Option<String>,
    /// Opération réversible en attente d'annulation (action, id, état avant).
    pub last_reversible_op: Option<(WorkspaceAction, String, WorkspaceState)>,
    /// Nom saisi / sample name en cours d'édition.
    pub edit_name: String,
}

impl State {
    /// Réinitialise l'éditeur de nom (création ou renommage).
    pub fn reset_edit(&mut self) {
        self.renaming = None;
        self.edit_name.clear();
    }
}

/// Messages de l'écran Workspaces.
#[derive(Debug, Clone)]
pub enum WorkspaceMessage {
    /// Recherche modifiée.
    SearchChanged(String),
    /// Filtre modifié.
    FilterChanged(Option<WorkspaceState>),
    /// Créer directement un workspace avec le sample name « Nouveau workspace ».
    CreateSample,
    /// Nom saisi lors de l'édition (création sample ou renommage).
    NameChanged(String),
    /// Demander le renommage d'un workspace (clic sur son nom).
    Rename(String),
    /// Valider le renommage / l'édition du nom en cours.
    SubmitRename,
    /// Annuler l'édition du nom en cours.
    CancelRename,
    /// Clic sur le corps d'une carte (hors nom) : un seul clic mémorise,
    /// un double-clic lance le workspace.
    CardClicked(String),
    /// Ouvrir la fiche détaillée d'un workspace.
    ShowDetails(String),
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
        WorkspaceMessage::CreateSample => {
            state.edit_name = "Nouveau workspace".to_string();
            state.renaming = None;
        }
        WorkspaceMessage::NameChanged(v) => state.edit_name = v.clone(),
        WorkspaceMessage::Rename(id) => {
            state.renaming = Some(id.clone());
        }
        WorkspaceMessage::SubmitRename => {}
        WorkspaceMessage::CancelRename => state.reset_edit(),
        WorkspaceMessage::CardClicked(_) => {}
        WorkspaceMessage::ShowDetails(_) => {}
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
pub fn counts(workspaces: &[Workspace]) -> (usize, usize, usize, usize, usize) {
    let total = workspaces.len();
    let running = workspaces
        .iter()
        .filter(|w| w.state == WorkspaceState::RUNNING)
        .count();
    let stopped = workspaces
        .iter()
        .filter(|w| w.state == WorkspaceState::STOPPED)
        .count();
    let starting = workspaces
        .iter()
        .filter(|w| w.state == WorkspaceState::STARTING)
        .count();
    let errors = workspaces
        .iter()
        .filter(|w| w.state == WorkspaceState::ERROR)
        .count();
    (total, running, stopped, starting, errors)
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
    pending_delete: Option<(&'a str, &'a str)>,
) -> Element<'a, Message> {
    let mut page = column![].spacing(Spacing::LG);

    let (total, running, stopped, starting, errors) = counts(workspaces);
    let filter_counts = [total, stopped, running, starting, errors];

    // Barre de recherche + filtres (les compteurs sont dans les boutons).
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

    let mut filters = row![search]
        .spacing(Spacing::SM)
        .align_y(iced::alignment::Vertical::Center);
    let filter_ids: &[&str] = &[
        crate::ui::ids::FILTER_ALL,
        crate::ui::ids::FILTER_STOPPED,
        crate::ui::ids::FILTER_RUNNING,
        crate::ui::ids::FILTER_STARTING,
        crate::ui::ids::FILTER_ERROR,
    ];
    for (((label, state_filter), filter_id), count) in FILTERS
        .iter()
        .zip(filter_ids.iter())
        .zip(filter_counts.iter())
    {
        let active = state.filter == *state_filter;
        let btn = button(text(format!("{} ({})", label, count)).size(FontSize::SM - 1.0))
            .on_press(Message::Workspaces(WorkspaceMessage::FilterChanged(
                *state_filter,
            )))
            .padding([Spacing::SM - 1.0, Spacing::MD])
            .style(components::button::filter_style(active));
        filters = filters.push(container(btn).id(*filter_id));
    }
    page = page.push(filters);

    // Grille responsive.
    let visible = visible_workspaces(state, workspaces);

    if visible.is_empty() {
        if workspaces.is_empty() {
            page = page.push(components::empty_state::<Message>(
                "Aucun workspace pour le moment",
                "Démarrez votre première instance n8n en un clic.",
                Some((
                    "Créer un workspace",
                    Message::Workspaces(WorkspaceMessage::CreateSample),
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
        let cards: Vec<WorkspaceCard<'a>> = visible.iter().map(|ws| WorkspaceCard { ws }).collect();
        page = page.push(grid(state, cards));
    }

    let _ = pending_delete; // modale de suppression gérée par `overlay`, hors scrollable
    page.into()
}

/// Modale à empiler hors scrollable (sur un `stack`), si présente.
pub fn overlay<'a>(
    state: &'a State,
    _workspaces: &'a [Workspace],
    pending_delete: Option<(&'a str, &'a str)>,
) -> Option<Element<'a, Message>> {
    // Pas de modale de création : la création se fait par une carte inline.
    if let Some((id, name)) = pending_delete {
        return Some(delete_modal(id, name));
    }
    let _ = state;
    None
}

struct WorkspaceCard<'a> {
    ws: &'a Workspace,
}

/// Grille responsive.
fn grid<'a>(state: &'a State, cards: Vec<WorkspaceCard<'a>>) -> Element<'a, Message> {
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
                r = r.push(card_view(state, c.ws));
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

/// Carte workspace. Le nom est cliquable pour le renommer en ligne.
fn card_view<'a>(state: &'a State, ws: &'a Workspace) -> Element<'a, Message> {
    let info = status::status_for(ws.state);

    // Pilule d'état : toujours une étiquette, jamais un bouton.
    let status_pill: Element<'a, Message> =
        components::pill::<Message>(info.label.clone(), info.tone);

    let renaming = state.renaming.as_deref() == Some(ws.id.as_str());

    let title = if renaming {
        // Renommage en ligne : input pré-rempli + OK / Annuler.
        column![
            components::input::input(&ws.name, &state.edit_name, |v| {
                Message::Workspaces(WorkspaceMessage::NameChanged(v))
            }),
            row![
                components::button::ghost::<Message>(
                    "Annuler",
                    Message::Workspaces(WorkspaceMessage::CancelRename)
                ),
                components::button::primary::<Message>(
                    "OK",
                    Message::Workspaces(WorkspaceMessage::SubmitRename)
                ),
            ]
            .spacing(Spacing::MD - 2.0)
            .align_y(iced::alignment::Vertical::Center)
            .height(iced::Length::Fixed(40.0)),
        ]
        .spacing(Spacing::SM - 2.0)
    } else {
        column![
            row![
                button(text(ws.name.clone()).size(FontSize::LG))
                    .on_press(Message::Workspaces(WorkspaceMessage::Rename(ws.id.clone())))
                    .padding([Spacing::SM - 2.0, 0.0])
                    .style(components::button::bare_button),
                Space::new().width(Length::Fill),
                status_pill,
                button(
                    iced::widget::row![components::icon::<Message>(
                        Icon::Settings,
                        14.0,
                        theme::MUTED
                    )]
                    .align_y(iced::alignment::Vertical::Center),
                )
                .on_press(Message::Workspaces(WorkspaceMessage::ShowDetails(
                    ws.id.clone()
                )))
                .padding([Spacing::XS, Spacing::SM - 1.0])
                .style(components::button::bare_button),
                button(
                    iced::widget::row![components::icon::<Message>(
                        Icon::Trash,
                        14.0,
                        theme::DANGER
                    )]
                    .align_y(iced::alignment::Vertical::Center),
                )
                .on_press(Message::Workspaces(WorkspaceMessage::RequestDelete(
                    ws.id.clone()
                )))
                .padding([Spacing::XS, Spacing::SM - 1.0])
                .style(components::button::bare_button),
            ]
            .spacing(Spacing::MD - 2.0)
            .align_y(iced::alignment::Vertical::Center),
            text(status::summary_line(ws))
                .size(FontSize::SM - 1.0)
                .style(theme::muted_text),
        ]
        .spacing(Spacing::SM - 2.0)
    };

    let badges = row![components::badge::<Message>(
        Icon::Git,
        "Git",
        ws.git.enabled
    ),]
    .spacing(Spacing::SM - 2.0);

    // Actions (retirées : plus de boutons sur les cartes).

    // Le clic sur le corps de la carte (hors bouton nom) lance le workspace
    // au double-clic ; le bouton nom interne consomme ses propres clics pour
    // le renommage et ne remonte pas vers le bouton carte.
    let body = column![title, badges].spacing(Spacing::LG - 2.0);
    components::card::<Message>(
        button(body)
            .width(Length::Fill)
            .padding([Spacing::SM - 2.0, 0.0])
            .style(components::button::bare_button)
            .on_press(Message::Workspaces(WorkspaceMessage::CardClicked(
                ws.id.clone(),
            ))),
    )
    .into()
}

fn delete_modal<'a>(id: &'a str, name: &'a str) -> Element<'a, Message> {
    components::modal::<Message>(
        column![
            row![
                components::icon::<Message>(Icon::Warning, FontSize::TITLE - 4.0, theme::DANGER),
                text("Supprimer ce workspace ?").size(FontSize::XL),
            ]
            .spacing(Spacing::MD - 2.0),
            text(format!(
                "« {name} » sera retiré du lanceur. Ses workflows exportés restent sur le disque."
            ))
            .size(FontSize::MD)
            .style(theme::muted_text),
            Space::new().height(Spacing::SM),
            row![
                components::button::ghost::<Message>(
                    "Annuler",
                    Message::Workspaces(WorkspaceMessage::CancelDelete)
                ),
                components::button::danger::<Message>(
                    "Supprimer",
                    Message::Workspaces(WorkspaceMessage::ConfirmDelete(id.to_string()))
                ),
            ]
            .spacing(Spacing::MD - 2.0),
        ]
        .spacing(Spacing::LG - 2.0),
        theme::Modal::CONFIRM_WIDTH,
    )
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
        assert_eq!(counts(&workspaces), (4, 1, 2, 0, 1));
    }

    #[test]
    fn test_rename_sets_and_clears_editing_state() {
        let mut state = State::default();
        update(&mut state, &WorkspaceMessage::Rename("ws-1".to_string()));
        assert_eq!(state.renaming.as_deref(), Some("ws-1"));
        update(
            &mut state,
            &WorkspaceMessage::NameChanged("Nouveau nom".to_string()),
        );
        assert_eq!(state.edit_name, "Nouveau nom");
        update(&mut state, &WorkspaceMessage::CancelRename);
        assert_eq!(state.renaming, None);
        assert_eq!(state.edit_name, "");
    }

    #[test]
    fn test_create_sample_sets_name_and_no_renaming() {
        let mut state = State::default();
        update(&mut state, &WorkspaceMessage::CreateSample);
        assert_eq!(state.edit_name, "Nouveau workspace");
        assert_eq!(state.renaming, None);
    }

    #[test]
    fn test_name_changed_stores_name() {
        let mut state = State::default();
        update(
            &mut state,
            &WorkspaceMessage::NameChanged("Mon projet".to_string()),
        );
        assert_eq!(state.edit_name, "Mon projet");
    }
}
