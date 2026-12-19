//! Écran **Workspaces** : recherche, filtres, grille responsive, modales.
//!
//! Découplage total : la vue n'appelle ni manager, ni disque, ni réseau ;
//! la sélection/filtrage pur est ici, les effets sont émis en `Message`.

use std::collections::{HashMap, HashSet};

use iced::widget::{Space, button, column, container, mouse_area, row, text};
use iced::{Element, Length};

use crate::app::Message;
use crate::core::models::{Workspace, WorkspaceState};
use crate::ui::components;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, FontSize, Spacing};
use crate::workspaces::status::{self, WorkspaceAction};
use crate::workspaces::status_data::{CiCardStatus, GitCardStatus};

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
    /// ID du workspace dont la réinitialisation Git est en attente de confirmation.
    pub reset_confirm_id: Option<String>,
    /// Id du workspace dont le nom est édité en ligne (renommage).
    pub renaming: Option<String>,
    /// Opération réversible en attente d'annulation (action, id, état avant).
    pub last_reversible_op: Option<(WorkspaceAction, String, WorkspaceState)>,
    /// Nom saisi / sample name en cours d'édition.
    pub edit_name: String,
    /// Ids des cartes actuellement face Git (face arrière affichée).
    pub flipped: HashSet<String>,
    /// Ids des cartes actuellement face CI/CD (face CI affichée).
    pub flipped_ci: HashSet<String>,
    /// Sélection CI fine par carte (chemins relatifs cochés).
    pub ci_selection: HashMap<String, HashSet<String>>,
    /// Nom de repo saisi par carte dans la config Git inline.
    pub inline_git_repo_names: HashMap<String, String>,
}

impl State {
    /// Réinitialise l'éditeur de nom (création ou renommage).
    pub fn reset_edit(&mut self) {
        self.renaming = None;
        self.edit_name.clear();
    }

    /// Ferme la modale de confirmation de réinitialisation Git.
    pub fn close_reset_confirm(&mut self) {
        self.reset_confirm_id = None;
    }
}

/// Hauteur fixe commune à toutes les cartes, face avant comme face arrière.
/// Tant que cette valeur ne change pas, il n'y a aucun layout shift lors du
/// basculement Git (flip).
const CARD_HEIGHT: f32 = 260.0;

/// Messages de l'écran Workspaces.
#[derive(Debug, Clone)]
pub enum WorkspaceMessage {
    /// Recherche modifiée.
    SearchChanged(String),
    /// Filtre modifié.
    FilterChanged(Option<WorkspaceState>),
    /// Nom saisi lors du renommage (clic sur le nom dans la carte).
    NameChanged(String),
    /// Demander le renommage d'un workspace (clic sur son nom).
    Rename(String),
    /// Valider le renommage / l'édition du nom en cours.
    SubmitRename,
    /// Annuler l'édition du nom en cours.
    CancelRename,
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
    /// Basculer une carte face Git / face avant.
    ToggleGit(String),
    /// Basculer une carte face CI/CD / face avant.
    ToggleCiCd(String),
    /// Cocher / décocher un workflow dans la sélection CI.
    ToggleCiSelection { id: String, rel: String },
    /// Persister la sélection CI fine sur disque.
    SaveCiSelection(String),
    /// Configurer GitHub : `gh` CLI si présent, sinon URL pré-remplie.
    ConfigureGitHubAccess,
    /// Valider la configuration Git inline (nom de repo + initialisation).
    SubmitInlineGitConfig { id: String, repo_name: String },
    /// Demander la réinitialisation Git (supprimer .git).
    ResetGit(String),
    /// Confirmer la réinitialisation Git.
    ConfirmGitReset(String),
    /// Annuler la confirmation de réinitialisation Git.
    CancelGitReset,
    /// Double-clic sur le fond vide du contenu : créer directement un
    /// workspace avec le sample name (« Nouveau workspace », dédupliqué).
    CreateWorkspace,
    /// Double-clic sur une carte : ouvrir le workspace (démarre s'il est
    /// arrêté, puis ouvre n8n). `WorkspaceAction::Open` est résolu par `app`.
    OpenWorkspace(String),
    /// Appui consommé par une zone opaque (carte, barre de filtres) : il ne
    /// doit jamais être interprété comme un clic sur le fond vide.
    ConsumePress,
}

/// Applique un message local (les effets longs sont gérés par `app`).
pub fn update(state: &mut State, message: &WorkspaceMessage) {
    match message {
        WorkspaceMessage::SearchChanged(v) => state.search = v.clone(),
        WorkspaceMessage::FilterChanged(f) => state.filter = *f,
        WorkspaceMessage::NameChanged(v) => state.edit_name = v.clone(),
        WorkspaceMessage::Rename(id) => {
            state.renaming = Some(id.clone());
        }
        WorkspaceMessage::SubmitRename => {}
        WorkspaceMessage::CancelRename => state.reset_edit(),
        WorkspaceMessage::RequestDelete(id) => state.pending_delete = Some(id.clone()),
        WorkspaceMessage::CancelDelete => state.pending_delete = None,
        WorkspaceMessage::ConfirmDelete(_) => state.pending_delete = None,
        WorkspaceMessage::Action(_, _) => {}
        WorkspaceMessage::UndoWorkspaceOp => {
            state.last_reversible_op = None;
        }
        WorkspaceMessage::ToggleGit(id) => {
            if state.flipped.contains(id) {
                state.flipped.remove(id);
            } else {
                state.flipped.insert(id.clone());
            }
        }
        WorkspaceMessage::ToggleCiCd(id) => {
            if state.flipped_ci.contains(id) {
                state.flipped_ci.remove(id);
            } else {
                state.flipped_ci.insert(id.clone());
            }
        }
        WorkspaceMessage::ToggleCiSelection { id, rel } => {
            let sel = state.ci_selection.entry(id.clone()).or_default();
            if sel.contains(rel) {
                sel.remove(rel);
            } else {
                sel.insert(rel.clone());
            }
        }
        WorkspaceMessage::SaveCiSelection(_id) => {
            // La persistance est gérée par `app` via un Task (désactive le busy).
        }
        WorkspaceMessage::ConfigureGitHubAccess => {
            // Décision (gh CLI ou URL pré-remplie) prise par `app`.
        }
        WorkspaceMessage::SubmitInlineGitConfig { id, .. } => {
            // L'action est gérée par `app` via un Task.
            state.inline_git_repo_names.remove(id);
        }
        WorkspaceMessage::ResetGit(id) => {
            state.reset_confirm_id = Some(id.clone());
        }
        WorkspaceMessage::ConfirmGitReset(_id) => {
            state.reset_confirm_id = None;
            state.reset_edit(); // vide edit_name si une création/renommage était en cours
        }
        WorkspaceMessage::CancelGitReset => {
            state.reset_confirm_id = None;
        }
        // Routés par `app` (création / ouverture) ; aucun effet local.
        WorkspaceMessage::CreateWorkspace | WorkspaceMessage::OpenWorkspace(_) => {}
        // Zone opaque : rien à faire, l'appui est simplement consommé côté vue.
        WorkspaceMessage::ConsumePress => {}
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
    flipped: &'a HashSet<String>,
    flipped_ci: &'a HashSet<String>,
    git_statuses: &'a HashMap<String, crate::workspaces::status_data::GitCardStatus>,
    ci_statuses: &'a HashMap<String, crate::workspaces::status_data::CiCardStatus>,
    ci_available: &'a HashMap<String, Vec<String>>,
    ci_selection: &'a HashMap<String, HashSet<String>>,
    token_present: bool,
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
    // La barre recherche/filtres est opaque : ses interstices ne sont pas du
    // « fond vide » et ne doivent donc pas créer de workspace.
    page = page
        .push(mouse_area(filters).on_press(Message::Workspaces(WorkspaceMessage::ConsumePress)));

    // Grille responsive.
    let visible = visible_workspaces(state, workspaces);

    if visible.is_empty() {
        if workspaces.is_empty() {
            page = page.push(components::empty_state::<Message>(
                "Aucun workspace pour le moment",
                "Double-cliquez sur l'espace vide pour créer votre premier workspace.",
                None,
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
        page = page.push(grid(
            state,
            cards,
            flipped,
            flipped_ci,
            git_statuses,
            ci_statuses,
            ci_available,
            ci_selection,
            token_present,
        ));
    }

    container(page).width(Length::Fill).into()
}

// Plus de modale : création par double-clic sur le fond vide,
// suppression et réinitialisation Git confirmées inline dans la carte.

struct WorkspaceCard<'a> {
    ws: &'a Workspace,
}

/// Grille responsive.
fn grid<'a>(
    state: &'a State,
    cards: Vec<WorkspaceCard<'a>>,
    flipped: &'a HashSet<String>,
    flipped_ci: &'a HashSet<String>,
    git_statuses: &'a HashMap<String, crate::workspaces::status_data::GitCardStatus>,
    ci_statuses: &'a HashMap<String, crate::workspaces::status_data::CiCardStatus>,
    ci_available: &'a HashMap<String, Vec<String>>,
    ci_selection: &'a HashMap<String, HashSet<String>>,
    token_present: bool,
) -> Element<'a, Message> {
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
                r = r.push(card_view(
                    state,
                    c.ws,
                    flipped,
                    flipped_ci,
                    git_statuses,
                    ci_statuses,
                    ci_available,
                    ci_selection,
                    token_present,
                ));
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
///
/// Toute carte est **opaque aux appuis** : un clic (même un double-clic rapide)
/// dans la carte n'atteint jamais le fond vide et ne peut donc pas créer de
/// workspace. Le double-clic sur la carte, lui, ouvre le workspace.
fn card_view<'a>(
    state: &'a State,
    ws: &'a Workspace,
    flipped: &'a HashSet<String>,
    flipped_ci: &'a HashSet<String>,
    git_statuses: &'a HashMap<String, crate::workspaces::status_data::GitCardStatus>,
    ci_statuses: &'a HashMap<String, crate::workspaces::status_data::CiCardStatus>,
    ci_available: &'a HashMap<String, Vec<String>>,
    ci_selection: &'a HashMap<String, HashSet<String>>,
    _token_present: bool,
) -> Element<'a, Message> {
    let face = if flipped_ci.contains(&ws.id) {
        card_view_ci(
            state,
            ws,
            ci_statuses,
            git_statuses,
            ci_available,
            ci_selection,
            _token_present,
        )
    } else if flipped.contains(&ws.id) {
        card_view_back(state, ws, git_statuses, _token_present)
    } else {
        card_view_front(state, ws)
    };
    card_shell(state, ws, face)
}

/// Enveloppe une carte dans sa zone de clic : appui consommé, double-clic
/// « ouvrir » quand la carte est dans son état normal (ni occupée, ni en
/// attente de confirmation inline).
fn card_shell<'a>(
    state: &State,
    ws: &Workspace,
    face: Element<'a, Message>,
) -> Element<'a, Message> {
    let normal = !state.busy.contains(&ws.id)
        && state.pending_delete.as_deref() != Some(ws.id.as_str())
        && state.reset_confirm_id.as_deref() != Some(ws.id.as_str());

    let area = mouse_area(face).on_press(Message::Workspaces(WorkspaceMessage::ConsumePress));

    if normal {
        area.on_double_click(Message::Workspaces(WorkspaceMessage::OpenWorkspace(
            ws.id.clone(),
        )))
        .into()
    } else {
        area.into()
    }
}

/// Carte face avant : nom, pastille, méta, CTA primaire, icônes secondaires.
fn card_view_front<'a>(state: &'a State, ws: &'a Workspace) -> Element<'a, Message> {
    let info = status::status_for(ws.state);
    let is_busy = state.busy.contains(&ws.id);

    // Barre d'accent gauche, colorée par ton d'état.
    let accent = container(Space::new())
        .width(Length::Fixed(4.0))
        .height(Length::Fill)
        .style(theme::accent_bar(info.tone));

    // En-tête : nom (cliquable → renommer en ligne) + pastille d'état.
    let is_renaming = state.renaming.as_deref() == Some(&ws.id);
    let name_edit: Element<'a, Message> = if is_renaming {
        components::input::input("", &state.edit_name, |v| {
            Message::Workspaces(WorkspaceMessage::NameChanged(v))
        })
        .width(Length::Fill)
        .into()
    } else {
        button(text(ws.name.clone()).size(FontSize::LG - 2.0))
            .on_press(Message::Workspaces(WorkspaceMessage::Rename(ws.id.clone())))
            .padding(0)
            .style(components::button::bare_button)
            .into()
    };
    let title = row![
        name_edit,
        Space::new().width(Length::Fill),
        components::pill::<Message>(info.label.clone(), info.tone),
    ]
    .spacing(Spacing::SM)
    .align_y(iced::alignment::Vertical::Center);

    // Méta contextuelle (port, activité).
    let meta = column![
        row![
            text("n8n")
                .size(FontSize::SM - 1.0)
                .style(theme::muted_text),
            text("·").size(FontSize::SM - 1.0).style(theme::muted_text),
            text(format!("port {}", ws.port))
                .size(FontSize::SM - 1.0)
                .style(theme::muted_text),
        ]
        .spacing(Spacing::XS)
        .align_y(iced::alignment::Vertical::Center),
        text(status::summary_line(ws))
            .size(FontSize::SM - 1.0)
            .style(theme::muted_text),
    ]
    .spacing(2.0);

    // Barre d'actions en bas de carte : actions normales, ou confirmation
    // inline de suppression si la carte est en attente. La confirmation de
    // réinitialisation Git n'est affichée que sur la face Git (là où
    // l'utilisateur a cliqué « Réinitialiser… »), pas sur la face principale,
    // qui doit conserver ses actions complètes (CTA + icônes secondaires).
    let actions: Element<'a, Message> = match state.pending_delete.as_deref() {
        Some(id) if id == ws.id => delete_confirm_view(ws),
        _ => card_actions_front(ws, is_busy),
    };

    let body = column![title, meta, Space::new().height(Length::Fill), actions,]
        .spacing(Spacing::MD)
        .height(Length::Fill);

    let card = container(
        row![
            accent,
            container(body).padding(Spacing::LG).width(Length::Fill),
        ]
        .height(Length::Fill),
    )
    .width(Length::Fill)
    .height(Length::Fixed(CARD_HEIGHT))
    .style(theme::card_with_tone(info.tone));

    card.into()
}

/// Barre d'actions d'une carte face avant.
///
/// Le CTA primaire dépend de l'état (`card_primary` de `status`) ;
/// une action secondaire « Ouvrir » s'ajoute quand le workspace tourne.
/// Les icônes Git / Settings / Trash restent secondaires et neutres.
fn card_actions_front<'a>(ws: &'a Workspace, is_busy: bool) -> Element<'a, Message> {
    if is_busy {
        return row![
            text("Opération en cours…")
                .size(FontSize::SM)
                .style(theme::muted_text)
        ]
        .into();
    }

    let (glyph, kind, color) = match ws.state {
        WorkspaceState::RUNNING => (
            Icon::Stop,
            components::button::ButtonKind::Ghost,
            theme::DANGER,
        ),
        WorkspaceState::STARTING => (
            Icon::Clock,
            components::button::ButtonKind::Ghost,
            theme::DISABLED,
        ),
        WorkspaceState::ERROR => (
            Icon::Update,
            components::button::ButtonKind::Primary,
            theme::ON_ACCENT,
        ),
        _ => (
            Icon::Play,
            components::button::ButtonKind::Primary,
            theme::ON_ACCENT,
        ),
    };

    let primary: Element<'a, Message> = components::button::icon_action::<Message>(
        glyph,
        status::card_primary_label(ws),
        Message::Workspaces(WorkspaceMessage::Action(
            status::card_primary(ws),
            ws.id.clone(),
        )),
        kind,
        color,
    )
    .into();

    // Bouton désactivé visuellement pendant STARTING (opération en vol).
    let primary = if ws.state == WorkspaceState::STARTING {
        // icon_action ne supporte pas encore le disabled ; on garde le visuel
        // « Démarrage… » et le manager refusera si l'état ne s'y prête pas.
        primary
    } else {
        primary
    };

    let secondary: Element<'a, Message> = if ws.state == WorkspaceState::RUNNING {
        components::button::icon_action::<Message>(
            Icon::External,
            "Ouvrir",
            Message::Workspaces(WorkspaceMessage::Action(
                WorkspaceAction::Open,
                ws.id.clone(),
            )),
            components::button::ButtonKind::Primary,
            theme::ON_ACCENT,
        )
        .into()
    } else {
        Space::new().width(0.0).into()
    };

    // Icônes secondaires : faible priorité visuelle, couleur neutre.
    let secondary_icons = row![
        components::button::icon_only::<Message>(
            Icon::Git,
            Message::Workspaces(WorkspaceMessage::ToggleGit(ws.id.clone())),
            theme::MUTED,
        ),
        components::button::icon_only::<Message>(
            Icon::CiCd,
            Message::Workspaces(WorkspaceMessage::ToggleCiCd(ws.id.clone())),
            theme::MUTED,
        ),
        components::button::icon_only::<Message>(
            Icon::Trash,
            Message::Workspaces(WorkspaceMessage::RequestDelete(ws.id.clone())),
            theme::DANGER,
        ),
    ]
    .spacing(Spacing::XS)
    .align_y(iced::alignment::Vertical::Center);

    row![
        primary,
        secondary,
        Space::new().width(Length::Fill),
        secondary_icons,
    ]
    .spacing(Spacing::SM)
    .align_y(iced::alignment::Vertical::Center)
    .into()
}

/// Confirmation inline de suppression d'un workspace (dans la carte, pas de modale).
fn delete_confirm_view<'a>(ws: &'a Workspace) -> Element<'a, Message> {
    row![
        text(format!("Supprimer « {} » ?", ws.name))
            .size(FontSize::SM)
            .style(theme::muted_text),
        Space::new().width(Length::Fill),
        components::button::ghost::<Message>(
            "Annuler",
            Message::Workspaces(WorkspaceMessage::CancelDelete)
        ),
        Space::new().width(Spacing::XS),
        components::button::danger::<Message>(
            "Supprimer",
            Message::Workspaces(WorkspaceMessage::ConfirmDelete(ws.id.clone())),
        ),
    ]
    .spacing(Spacing::SM)
    .align_y(iced::alignment::Vertical::Center)
    .into()
}

/// Confirmation inline de réinitialisation Git d'un workspace (dans la carte, pas de modale).
fn reset_confirm_view<'a>(ws: &'a Workspace) -> Element<'a, Message> {
    // Un remote configuré sera supprimé avec le dépôt local : la règle est
    // « pas de dépôt git dans le launcher ⇒ pas de dépôt git distant ».
    let message = if ws.git.remote_url.is_some() {
        format!(
            "Réinitialiser Git et supprimer le dépôt distant pour « {} » ?",
            ws.name
        )
    } else {
        format!("Réinitialiser Git pour « {} » ?", ws.name)
    };
    // La rangée de confirmation porte déjà son `Space::Fill` pour pousser les
    // boutons à droite. Elle est rendue directement comme pied de carte (pleine
    // largeur) et jamais imbriquée dans une autre `Row` avec `Space::Fill` :
    // sinon son budget de largeur s'effondre (compression iced) et les boutons
    // « Annuler » / « Réinitialiser » deviennent invisibles.
    row![
        text(message).size(FontSize::SM).style(theme::muted_text),
        Space::new().width(Length::Fill),
        components::button::ghost::<Message>(
            "Annuler",
            Message::Workspaces(WorkspaceMessage::CancelGitReset)
        ),
        Space::new().width(Spacing::XS),
        components::button::danger::<Message>(
            "Réinitialiser",
            Message::Workspaces(WorkspaceMessage::ConfirmGitReset(ws.id.clone())),
        ),
    ]
    .spacing(Spacing::SM)
    .align_y(iced::alignment::Vertical::Center)
    .width(Length::Fill)
    .into()
}

/// Suggère un nom de dépôt GitHub à partir du nom du workspace.
///
/// Kebab-case minuscule, sans camelCase ni PascalCase (voir
/// [`crate::github::api::normalize_repo_name`]) ; un nom vide retombe sur
/// `n8n-workspace`. Pur et testé : la valeur pré-remplie doit être stable
/// entre deux rendus.
fn suggest_repo_name(name: &str) -> String {
    crate::github::api::normalize_repo_name(name)
}

/// Carte face arrière : état Git, checklist de préparation.
/// Carte face arrière : état Git, checklist de préparation.
///
/// Plus de champs texte inline : le token et le nom de repo migrent vers une
/// modale dédiée. La checklist (5 lignes) tient toujours dans la hauteur fixe.
fn card_view_back<'a>(
    state: &'a State,
    ws: &'a Workspace,
    git_statuses: &'a HashMap<String, crate::workspaces::status_data::GitCardStatus>,
    token_present: bool,
) -> Element<'a, Message> {
    let default_git = GitCardStatus::default();
    let git = git_statuses.get(&ws.id).unwrap_or(&default_git);
    let tone = status::git_tone(git);

    // Flèche de retour en haut à gauche.
    let back = button(text("←").size(FontSize::MD))
        .on_press(Message::Workspaces(WorkspaceMessage::ToggleGit(
            ws.id.clone(),
        )))
        .padding([Spacing::XS, Spacing::SM])
        .style(theme::ghost_button);

    let label = match git.initialized {
        true if git.remote => "Git configuré",
        true => "Git initialisé",
        false => "Pas de dépôt",
    };
    let pill = components::pill::<Message>(label, tone);

    // En-tête : retour à gauche, titre, pastille d'état à droite.
    let header = row![
        back,
        text("Git").size(FontSize::LG - 2.0),
        Space::new().width(Length::Fill),
        pill,
    ]
    .align_y(iced::alignment::Vertical::Center)
    .spacing(Spacing::SM);

    // Helper pour créer une ligne de checklist avec icône.
    let check = |label: String, ok: bool| -> Element<'a, Message> {
        let (icon, color) = if ok {
            (Icon::Check, theme::SUCCESS)
        } else {
            (Icon::Clock, theme::MUTED)
        };
        row![
            components::icon::<Message>(icon, FontSize::SM, color),
            text(label).size(FontSize::SM),
        ]
        .spacing(Spacing::XS)
        .into()
    };

    // Checklist unique, toujours visible (5 lignes ~ 120 px).
    let checklist = column![
        check("Token GitHub".to_string(), token_present),
        check("Dépôt initialisé".to_string(), git.initialized),
        check("Remote".to_string(), git.remote),
        check("Branche dev".to_string(), git.branch_dev),
        check("Fichiers propres".to_string(), !git.dirty),
    ]
    .spacing(Spacing::XS);

    // Action principale selon le cas, sans formulaire inline.
    // Quand une réinitialisation est en attente de confirmation, on affiche
    // la confirmation inline (même sur la face Git) pour éviter de devoir
    // retourner sur la face avant.
    let resetting = state.reset_confirm_id.as_deref() == Some(ws.id.as_str());
    let primary: Element<'a, Message> = if !token_present {
        components::button::primary::<Message>(
            "Configurer GitHub",
            Message::Workspaces(WorkspaceMessage::ConfigureGitHubAccess),
        )
        .into()
    } else if !git.initialized {
        let repo_name = suggest_repo_name(&ws.name);
        let action_label = if git.remote {
            "Initialiser et pousser"
        } else {
            "Créer le repo et pousser"
        };
        components::button::primary::<Message>(
            action_label,
            Message::Workspaces(WorkspaceMessage::SubmitInlineGitConfig {
                id: ws.id.clone(),
                repo_name,
            }),
        )
        .into()
    } else {
        // Lien discret : réinitialisation (confirmation inline sur la même face).
        iced::widget::button(text("Réinitialiser…").size(FontSize::SM))
            .on_press(Message::Workspaces(WorkspaceMessage::ResetGit(
                ws.id.clone(),
            )))
            .padding([Spacing::XS, 0.0])
            .style(components::button::bare_button)
            .into()
    };

    // La confirmation inline occupe toute la largeur de la carte et ne doit
    // pas être enveloppée dans une rangée `Space::Fill` (double Fill imbriqué
    // = effondrement du layout). Elle est donc rendue directement comme pied.
    let footer: Element<'a, Message> = if resetting {
        reset_confirm_view(ws)
    } else {
        row![primary, Space::new().width(Length::Fill)]
            .align_y(iced::alignment::Vertical::Center)
            .into()
    };

    let card = container(
        column![header, checklist, Space::new().height(Length::Fill), footer,]
            .spacing(Spacing::MD)
            .height(Length::Fill)
            .padding(Spacing::LG),
    )
    .width(Length::Fill)
    .height(Length::Fixed(CARD_HEIGHT))
    .style(theme::card);

    card.into()
}

/// Carte face CI/CD : état CI, checklist de préparation.
///
/// Si le repo Git n'est pas prêt (pas initialisé ou pas de remote), affiche
/// une checklist indiquant qu'il faut configurer Git d'abord, avec un bouton
/// pour flipper vers la face Git. Sinon, affiche l'état CI (harness, pipelines,
/// dernier run) et les actions appropriées.
fn card_view_ci<'a>(
    state: &'a State,
    ws: &'a Workspace,
    ci_statuses: &'a HashMap<String, crate::workspaces::status_data::CiCardStatus>,
    git_statuses: &'a HashMap<String, crate::workspaces::status_data::GitCardStatus>,
    ci_available: &'a HashMap<String, Vec<String>>,
    ci_selection: &'a HashMap<String, HashSet<String>>,
    _token_present: bool,
) -> Element<'a, Message> {
    let default_git = GitCardStatus::default();
    let git = git_statuses.get(&ws.id).unwrap_or(&default_git);
    let git_ready = git.initialized && git.remote;

    let default_ci = CiCardStatus::default();
    let ci = ci_statuses.get(&ws.id).unwrap_or(&default_ci);
    let tone = status::ci_tone(ci, git_ready);

    // Workflows découverts sur disque et sélection courante de ce workspace.
    let available = ci_available.get(&ws.id).cloned().unwrap_or_default();
    // Sélection locale (toggle immédiat) avec fallback sur la sélection persistée.
    let my_selection = state
        .ci_selection
        .get(&ws.id)
        .cloned()
        .or_else(|| ci_selection.get(&ws.id).cloned())
        .unwrap_or_default();

    // Flèche de retour en haut à gauche.
    let back = button(text("←").size(FontSize::MD))
        .on_press(Message::Workspaces(WorkspaceMessage::ToggleCiCd(
            ws.id.clone(),
        )))
        .padding([Spacing::XS, Spacing::SM])
        .style(theme::ghost_button);

    let label = if !git_ready {
        "Repo non prêt"
    } else if ci.enabled {
        "CI active"
    } else {
        "CI inactive"
    };
    let pill = components::pill::<Message>(label, tone);

    // En-tête : retour à gauche, titre, pastille d'état à droite.
    let header = row![
        back,
        text("CI/CD").size(FontSize::LG - 2.0),
        Space::new().width(Length::Fill),
        pill,
    ]
    .align_y(iced::alignment::Vertical::Center)
    .spacing(Spacing::SM);

    // Helper pour créer une ligne de checklist avec icône.
    let check = |label: String, ok: bool| -> Element<'a, Message> {
        let (icon, color) = if ok {
            (Icon::Check, theme::SUCCESS)
        } else {
            (Icon::Clock, theme::MUTED)
        };
        row![
            components::icon::<Message>(icon, FontSize::SM, color),
            text(label).size(FontSize::SM),
        ]
        .spacing(Spacing::XS)
        .into()
    };

    // Checklist selon l'état du repo Git.
    let checklist = if !git_ready {
        column![
            check("Dépôt Git initialisé".to_string(), git.initialized),
            check("Remote configuré".to_string(), git.remote),
        ]
        .spacing(Spacing::XS)
    } else if !ci.enabled {
        column![
            check("Repo prêt pour CI".to_string(), true),
            check(
                "Harness CI (.github/workflows/n8n-ci.yml)".to_string(),
                ci.enabled
            ),
            check("Pipelines sélectionnés".to_string(), ci.selected_count > 0),
        ]
        .spacing(Spacing::XS)
    } else {
        let selected_count = my_selection.len();
        let last_run_label = ci.last_run_status.as_deref().unwrap_or("—");
        let last_run_time = ci.last_run_at.as_deref().unwrap_or("—");
        column![
            check("Repo prêt pour CI".to_string(), true),
            check("Harness CI actif".to_string(), ci.enabled),
            check(
                format!("Pipelines sélectionnés ({})", selected_count),
                selected_count > 0
            ),
            {
                let r: Element<'a, Message> = row![
                    components::icon::<Message>(Icon::Clock, FontSize::SM, theme::MUTED),
                    text(format!(
                        "Dernier run: {} à {}",
                        last_run_label, last_run_time
                    ))
                    .size(FontSize::SM),
                ]
                .spacing(Spacing::XS)
                .into();
                r
            },
        ]
        .spacing(Spacing::XS)
    };

    // Sélection fine des workflows quand la CI est active.
    let selection_view: Element<'a, Message> = if ci.enabled && !available.is_empty() {
        let mut items: Vec<Element<'a, Message>> = Vec::new();
        for rel in &available {
            let checked = my_selection.contains(rel);
            let label = rel.strip_prefix("n8nPipelines/").unwrap_or(rel);
            items.push(
                row![
                    components::button::icon_only::<Message>(
                        if checked { Icon::Check } else { Icon::Clock },
                        Message::Workspaces(WorkspaceMessage::ToggleCiSelection {
                            id: ws.id.clone(),
                            rel: rel.clone(),
                        }),
                        if checked {
                            theme::SUCCESS
                        } else {
                            theme::MUTED
                        },
                    ),
                    text(label.to_string()).size(FontSize::SM),
                ]
                .spacing(Spacing::XS)
                .align_y(iced::alignment::Vertical::Center)
                .into(),
            );
        }
        container(
            column![
                text("Workflows à exécuter en CI")
                    .size(FontSize::SM - 1.0)
                    .style(theme::muted_text),
                column(items).spacing(Spacing::XS),
            ]
            .spacing(Spacing::XS),
        )
        .padding([Spacing::SM, 0.0])
        .into()
    } else {
        Space::new().width(0.0).height(0.0).into()
    };

    // Action principale selon le cas.
    let primary: Element<'a, Message> = if !git_ready {
        // Repo pas prêt : bouton pour aller configurer Git (flip vers face Git)
        components::button::primary::<Message>(
            "Configurer Git",
            Message::Workspaces(WorkspaceMessage::ToggleGit(ws.id.clone())),
        )
        .into()
    } else if !ci.enabled {
        // Repo prêt mais CI pas activée : bouton pour activer
        components::button::primary::<Message>(
            "Activer la CI",
            Message::Workspaces(WorkspaceMessage::Action(
                WorkspaceAction::EnableCi,
                ws.id.clone(),
            )),
        )
        .into()
    } else {
        // CI active : bouton désactiver + appliquer sélection
        row![
            components::button::danger::<Message>(
                "Désactiver la CI",
                Message::Workspaces(WorkspaceMessage::Action(
                    WorkspaceAction::DisableCi,
                    ws.id.clone(),
                )),
            ),
            components::button::primary::<Message>(
                "Appliquer sélection",
                Message::Workspaces(WorkspaceMessage::SaveCiSelection(ws.id.clone())),
            ),
        ]
        .spacing(Spacing::SM)
        .align_y(iced::alignment::Vertical::Center)
        .into()
    };

    let footer =
        row![primary, Space::new().width(Length::Fill)].align_y(iced::alignment::Vertical::Center);

    let card = container(
        column![
            header,
            checklist,
            selection_view,
            Space::new().height(Length::Fill),
            footer,
        ]
        .spacing(Spacing::MD)
        .height(Length::Fill)
        .padding(Spacing::LG),
    )
    .width(Length::Fill)
    .height(Length::Fixed(CARD_HEIGHT))
    .style(theme::card);

    card.into()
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
    fn test_name_changed_stores_name() {
        let mut state = State::default();
        update(
            &mut state,
            &WorkspaceMessage::NameChanged("Mon projet".to_string()),
        );
        assert_eq!(state.edit_name, "Mon projet");
    }

    #[test]
    fn test_toggle_git_flips_state() {
        let mut state = State::default();
        let id = "ws-1".to_string();
        assert!(!state.flipped.contains(&id));
        update(&mut state, &WorkspaceMessage::ToggleGit(id.clone()));
        assert!(state.flipped.contains(&id));
        update(&mut state, &WorkspaceMessage::ToggleGit(id.clone()));
        assert!(!state.flipped.contains(&id));
    }

    #[test]
    fn test_multiple_flipped_independent() {
        let mut state = State::default();
        update(&mut state, &WorkspaceMessage::ToggleGit("ws-1".to_string()));
        update(&mut state, &WorkspaceMessage::ToggleGit("ws-2".to_string()));
        assert!(state.flipped.contains("ws-1"));
        assert!(state.flipped.contains("ws-2"));
        // Toggle one back
        update(&mut state, &WorkspaceMessage::ToggleGit("ws-1".to_string()));
        assert!(!state.flipped.contains("ws-1"));
        assert!(state.flipped.contains("ws-2"));
    }

    #[test]
    fn test_reset_git_confirmation_is_per_workspace_and_cleared() {
        let mut state = State::default();

        // Demander le reset sur ws-1 : la confirmation est posée pour ce workspace seulement.
        update(&mut state, &WorkspaceMessage::ResetGit("ws-1".to_string()));
        assert_eq!(state.reset_confirm_id.as_deref(), Some("ws-1"));

        // Une confirmation pour ws-2 ne doit pas écraser celle de ws-1.
        update(&mut state, &WorkspaceMessage::ResetGit("ws-2".to_string()));
        assert_eq!(state.reset_confirm_id.as_deref(), Some("ws-2"));

        // Annuler efface la confirmation en cours.
        update(&mut state, &WorkspaceMessage::CancelGitReset);
        assert_eq!(state.reset_confirm_id.as_deref(), None);

        // Re-poser puis confirmer : la confirmation est effacée (cohérence avec ConfirmDelete).
        update(&mut state, &WorkspaceMessage::ResetGit("ws-1".to_string()));
        assert_eq!(state.reset_confirm_id.as_deref(), Some("ws-1"));
        update(
            &mut state,
            &WorkspaceMessage::ConfirmGitReset("ws-1".to_string()),
        );
        assert_eq!(state.reset_confirm_id.as_deref(), None);
    }

    #[test]
    fn test_suggest_repo_name_normalizes() {
        // Kebab-case minuscule, sans camelCase ni PascalCase.
        assert_eq!(suggest_repo_name("Mon Workspace N8N"), "mon-workspace-n8n");
        assert_eq!(suggest_repo_name("  Projet  #1  "), "projet-1");
        assert_eq!(suggest_repo_name("Mon-Repo"), "mon-repo");
        assert_eq!(suggest_repo_name("monWorkspace"), "mon-workspace");
        assert_eq!(suggest_repo_name("MonWorkspace"), "mon-workspace");
        assert_eq!(suggest_repo_name("--"), "n8n-workspace");
        assert_eq!(suggest_repo_name(""), "n8n-workspace");
    }

    #[test]
    fn test_view_smoke_empty() {
        let state = State::default();
        let workspaces: Vec<Workspace> = vec![];
        let flipped = HashSet::new();
        let flipped_ci = HashSet::new();
        let git_statuses = HashMap::new();
        let ci_statuses = HashMap::new();
        let ci_available = HashMap::new();
        let ci_selection = HashMap::new();
        let _ = view(
            &state,
            &workspaces,
            &flipped,
            &flipped_ci,
            &git_statuses,
            &ci_statuses,
            &ci_available,
            &ci_selection,
            false,
        );
    }

    /// Collecte les bornes de tous les textes d'un arbre de widgets.
    ///
    /// Sert aux tests de layout : en iced, un widget `Text` ne mesure pas son
    /// propre bouton parent ; on retrouve donc chaque libellé par son contenu
    /// et on vérifie que sa largeur allouée reste exploitable.
    struct TextBounds {
        entries: Vec<(String, iced::Rectangle)>,
    }

    impl iced::advanced::widget::Operation for TextBounds {
        fn traverse(
            &mut self,
            operate: &mut dyn FnMut(&mut dyn iced::advanced::widget::Operation),
        ) {
            operate(self);
        }

        fn text(&mut self, _id: Option<&iced::widget::Id>, bounds: iced::Rectangle, text: &str) {
            self.entries.push((text.to_string(), bounds));
        }
    }

    /// Renderer headless `tiny-skia` (pas de GPU ni d'affichage requis),
    /// partagé par les mesures de layout d'un même test.
    fn test_renderer() -> iced::Renderer {
        use iced::advanced::renderer::Headless;

        iced::futures::executor::block_on(<iced::Renderer as Headless>::new(
            iced::Font::DEFAULT,
            iced::Pixels(16.0),
            Some("tiny-skia"),
        ))
        .expect("renderer headless tiny-skia indisponible")
    }

    /// Calcule les bornes de tous les textes d'un `Element` pour une taille
    /// donnée.
    fn layout_text_bounds(
        renderer: &iced::Renderer,
        element: &mut Element<'_, Message>,
        width: f32,
        height: f32,
    ) -> Vec<(String, iced::Rectangle)> {
        use iced::advanced::layout::{Layout, Limits};
        use iced::advanced::widget::Tree;

        let mut tree = Tree::new(element.as_widget());
        let limits = Limits::new(iced::Size::ZERO, iced::Size::new(width, height));
        let node = element.as_widget_mut().layout(&mut tree, renderer, &limits);
        let mut operation = TextBounds {
            entries: Vec::new(),
        };
        element
            .as_widget_mut()
            .operate(&mut tree, Layout::new(&node), renderer, &mut operation);
        operation.entries
    }

    /// Largeur naturelle (non contrainte) d'un libellé de bouton au même
    /// style que dans la carte. Sert de référence indépendante de la police
    /// système du CI.
    fn natural_label_width(renderer: &iced::Renderer, label: &'static str) -> f32 {
        let mut probe: Element<'_, Message> = text(label).size(FontSize::SM).into();
        layout_text_bounds(renderer, &mut probe, 2000.0, CARD_HEIGHT)[0]
            .1
            .width
    }

    #[test]
    fn test_git_reset_confirmation_buttons_keep_usable_width_on_card() {
        use crate::workspaces::status_data::GitCardStatus;

        let mut state = State {
            reset_confirm_id: Some("ws-1".to_string()),
            ..Default::default()
        };
        let ws = workspace("ws-1", "Alpha", WorkspaceState::STOPPED);
        let mut git_statuses = HashMap::new();
        git_statuses.insert(
            ws.id.clone(),
            GitCardStatus {
                initialized: true,
                ..Default::default()
            },
        );

        // Largeur réelle d'une carte en grille 2 colonnes dans la fenêtre par
        // défaut (1180 - 2×28 de padding - 16 de gap, le tout / 2).
        let card_width = 554.0;
        let renderer = test_renderer();
        let natural_cancel = natural_label_width(&renderer, "Annuler");
        let natural_reset = natural_label_width(&renderer, "Réinitialiser");

        let mut element = card_view_back(&state, &ws, &git_statuses, true);
        let bounds = layout_text_bounds(&renderer, &mut element, card_width, CARD_HEIGHT);

        let find = |label: &str| -> iced::Rectangle {
            bounds
                .iter()
                .find(|(content, _)| content == label)
                .map(|(_, rect)| *rect)
                .unwrap_or_else(|| {
                    panic!(
                        "libellé {label:?} absent du layout de la face Git ; textes: {:?}",
                        bounds
                            .iter()
                            .map(|(content, _)| content.as_str())
                            .collect::<Vec<_>>()
                    )
                })
        };

        let cancel = find("Annuler");
        let reset = find("Réinitialiser");

        // Régression : quand la ligne de confirmation était imbriquée dans une
        // autre `Row` avec `Space::Fill`, iced comprimait la rangée interne et
        // les deux boutons perdaient la moitié de leur largeur (texte tronqué,
        // boutons quasi invisibles). La largeur allouée à chaque libellé doit
        // rester proche de sa largeur naturelle.
        assert!(
            cancel.width >= natural_cancel * 0.9,
            "le bouton Annuler est écrasé: {} px alloués pour {} px naturels ({cancel:?})",
            cancel.width,
            natural_cancel
        );
        assert!(
            reset.width >= natural_reset * 0.9,
            "le bouton Réinitialiser est écrasé: {} px alloués pour {} px naturels ({reset:?})",
            reset.width,
            natural_reset
        );

        // Les deux actions doivent rester à l'intérieur de la carte, dans
        // l'ordre Annuler puis Réinitialiser, sans se chevaucher.
        for (name, rect) in [("Annuler", cancel), ("Réinitialiser", reset)] {
            assert!(
                rect.x >= 0.0 && rect.x + rect.width <= card_width + 0.5,
                "{name} déborde de la carte ({card_width}px): {rect:?}"
            );
        }
        assert!(
            cancel.x + cancel.width <= reset.x + 0.5,
            "les boutons se chevauchent: Annuler={cancel:?}, Réinitialiser={reset:?}"
        );

        // Le clic annule bien la confirmation (et non une autre action).
        drop(element);
        state.reset_confirm_id = Some("ws-1".to_string());
        update(&mut state, &WorkspaceMessage::CancelGitReset);
        assert_eq!(state.reset_confirm_id, None);
    }

    #[test]
    fn test_view_smoke_with_workspace() {
        let state = State {
            search: "test".to_string(),
            ..Default::default()
        };
        let ws = Workspace::new(
            "ws1".to_string(),
            "Test".to_string(),
            std::path::PathBuf::from("/tmp/ws"),
            5678,
            crate::core::models::DbConfig::new(crate::core::models::DbMode::NONE),
        );
        let workspaces = vec![ws];
        let flipped = HashSet::new();
        let flipped_ci = HashSet::new();
        let git_statuses = HashMap::new();
        let ci_statuses = HashMap::new();
        let ci_available = HashMap::new();
        let ci_selection = HashMap::new();
        let _ = view(
            &state,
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
}
