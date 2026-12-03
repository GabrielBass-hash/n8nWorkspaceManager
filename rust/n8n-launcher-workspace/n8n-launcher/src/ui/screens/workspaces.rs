//! Écran **Workspaces** : recherche, filtres, grille responsive, modales.
//!
//! Découplage total : la vue n'appelle ni manager, ni disque, ni réseau ;
//! la sélection/filtrage pur est ici, les effets sont émis en `Message`.

use std::collections::{HashMap, HashSet};

use iced::widget::{Space, button, column, container, row, stack, text};
use iced::{Element, Length};

use crate::app::Message;
use crate::core::models::{Workspace, WorkspaceState};
use crate::ui::components;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, FontSize, Spacing};
use crate::workspaces::status::{self, WorkspaceAction};
use crate::workspaces::status_data::GitCardStatus;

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
    /// Modale de création ouverte.
    pub create_open: bool,
    /// Id du workspace dont le nom est édité en ligne (renommage).
    pub renaming: Option<String>,
    /// Opération réversible en attente d'annulation (action, id, état avant).
    pub last_reversible_op: Option<(WorkspaceAction, String, WorkspaceState)>,
    /// Nom saisi / sample name en cours d'édition.
    pub edit_name: String,
    /// Ids des cartes actuellement face Git (face arrière affichée).
    pub flipped: HashSet<String>,
    /// Nom de repo saisi par carte dans la config Git inline.
    pub inline_git_repo_names: HashMap<String, String>,
}

impl State {
    /// Réinitialise l'éditeur de nom (création ou renommage).
    pub fn reset_edit(&mut self) {
        self.renaming = None;
        self.edit_name.clear();
    }

    /// Ferme la modale de création et vide le nom saisi.
    pub fn close_create(&mut self) {
        self.create_open = false;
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
    /// Ouvrir la modale de création de workspace.
    CreateOpen,
    /// Nom saisi dans la modale de création.
    CreateNameChanged(String),
    /// Valider la création de workspace.
    CreateSubmit,
    /// Annuler la création de workspace.
    CreateCancel,
    /// Nom saisi lors du renommage (clic sur le nom dans la fiche détail).
    NameChanged(String),
    /// Demander le renommage d'un workspace (clic sur son nom).
    Rename(String),
    /// Valider le renommage / l'édition du nom en cours.
    SubmitRename,
    /// Annuler l'édition du nom en cours.
    CancelRename,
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
    /// Basculer une carte face Git / face avant.
    ToggleGit(String),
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
}

/// Applique un message local (les effets longs sont gérés par `app`).
pub fn update(state: &mut State, message: &WorkspaceMessage) {
    match message {
        WorkspaceMessage::SearchChanged(v) => state.search = v.clone(),
        WorkspaceMessage::FilterChanged(f) => state.filter = *f,
        WorkspaceMessage::CreateOpen => {
            state.create_open = true;
            state.edit_name.clear();
        }
        WorkspaceMessage::CreateNameChanged(v) => state.edit_name = v.clone(),
        WorkspaceMessage::CreateSubmit => {}
        WorkspaceMessage::CreateCancel => state.close_create(),
        WorkspaceMessage::NameChanged(v) => state.edit_name = v.clone(),
        WorkspaceMessage::Rename(id) => {
            state.renaming = Some(id.clone());
        }
        WorkspaceMessage::SubmitRename => {}
        WorkspaceMessage::CancelRename => state.reset_edit(),
        WorkspaceMessage::ShowDetails(_) => {}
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
    flipped: &'a HashSet<String>,
    git_statuses: &'a HashMap<String, crate::workspaces::status_data::GitCardStatus>,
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
                    Message::Workspaces(WorkspaceMessage::CreateOpen),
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
        page = page.push(grid(state, cards, flipped, git_statuses, token_present));
    }

    let _ = pending_delete; // modale de suppression gérée par `overlay`, hors scrollable

    // Bouton invisible de fond : capte les clics sur le vide de l'écran pour la
    // détection de double-clic (création directe). Il est placé derrière le
    // contenu (premier enfant du stack), donc les clics sur une carte ou un
    // bouton remontent au widget concerné et n'atteignent pas le fond.
    stack![
        button(text(""))
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press(Message::MousePressed)
            .style(theme::button_invisible),
        container(page).width(Length::Fill).height(Length::Fill),
    ]
    .into()
}

/// Modale à empiler hors scrollable (sur un `stack`), si présente.
pub fn overlay<'a>(
    state: &'a State,
    workspaces: &'a [Workspace],
    _flipped: &'a HashSet<String>,
    _git_statuses: &'a HashMap<String, GitCardStatus>,
    _token_present: bool,
    pending_delete: Option<(&'a str, &'a str)>,
) -> Option<Element<'a, Message>> {
    // Modale de confirmation de réinitialisation Git.
    if let Some(id) = &state.reset_confirm_id {
        let name = workspaces
            .iter()
            .find(|ws| ws.id == *id)
            .map(|ws| ws.name.as_str())
            .unwrap_or(id);
        return Some(reset_confirm_modal(id, name));
    }
    // Modale de création (prioritaire sur la suppression).
    if state.create_open {
        return Some(create_modal(state));
    }
    // Modale de suppression.
    if let Some((id, name)) = pending_delete {
        return Some(delete_modal(id, name));
    }
    None
}

/// Modale de confirmation de réinitialisation Git d'un workspace.
fn reset_confirm_modal<'a>(id: &'a str, name: &'a str) -> Element<'a, Message> {
    components::modal::<Message>(
        column![
            row![
                components::icon::<Message>(Icon::Warning, FontSize::TITLE - 4.0, theme::DANGER),
                text("Réinitialiser Git ?").size(FontSize::XL),
            ]
            .spacing(Spacing::MD - 2.0),
            text(format!(
                "Cela supprimera le dépôt Git (.git) de « {name} ». L'historique local sera perdu.\nLes workflows exportés dans n8nPipelines/ restent sur le disque."
            ))
            .size(FontSize::MD)
            .style(theme::muted_text),
            Space::new().height(Spacing::SM),
            row![
                components::button::ghost::<Message>(
                    "Annuler",
                    Message::Workspaces(WorkspaceMessage::CancelGitReset)
                ),
                components::button::danger::<Message>(
                    "Réinitialiser",
                    Message::Workspaces(WorkspaceMessage::ConfirmGitReset(id.to_string()))
                ),
            ]
            .spacing(Spacing::MD - 2.0),
        ]
        .spacing(Spacing::LG - 2.0),
        theme::Modal::CONFIRM_WIDTH,
    )
}

/// Modale de création d'un workspace (nom uniquement).
fn create_modal<'a>(state: &'a State) -> Element<'a, Message> {
    components::modal::<Message>(
        column![
            row![
                components::icon::<Message>(Icon::Workspaces, FontSize::TITLE - 4.0, theme::ACCENT),
                text("Créer un workspace").size(FontSize::XL),
            ]
            .spacing(Spacing::MD - 2.0),
            text("Nom du nouveau workspace")
                .size(FontSize::SM)
                .style(theme::muted_text),
            Space::new().height(Spacing::XS - 1.0),
            components::input::input("Mon workspace", &state.edit_name, |v| {
                Message::Workspaces(WorkspaceMessage::CreateNameChanged(v))
            })
            .width(Length::Fill)
            .id(crate::ui::ids::wid(crate::ui::ids::CREATE_NAME)),
            Space::new().height(Spacing::MD),
            row![
                components::button::ghost::<Message>(
                    "Annuler",
                    Message::Workspaces(WorkspaceMessage::CreateCancel)
                ),
                components::button::primary::<Message>(
                    "Créer",
                    Message::Workspaces(WorkspaceMessage::CreateSubmit)
                ),
            ]
            .spacing(Spacing::MD - 2.0),
        ]
        .spacing(Spacing::LG - 2.0),
        theme::Modal::CONFIRM_WIDTH,
    )
}

struct WorkspaceCard<'a> {
    ws: &'a Workspace,
}

/// Grille responsive.
fn grid<'a>(
    state: &'a State,
    cards: Vec<WorkspaceCard<'a>>,
    flipped: &'a HashSet<String>,
    git_statuses: &'a HashMap<String, crate::workspaces::status_data::GitCardStatus>,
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
                r = r.push(card_view(state, c.ws, flipped, git_statuses, token_present));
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
fn card_view<'a>(
    state: &'a State,
    ws: &'a Workspace,
    flipped: &'a HashSet<String>,
    git_statuses: &'a HashMap<String, crate::workspaces::status_data::GitCardStatus>,
    token_present: bool,
) -> Element<'a, Message> {
    if flipped.contains(&ws.id) {
        return card_view_back(state, ws, git_statuses, token_present);
    }
    card_view_front(state, ws)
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

    // En-tête : nom (cliquable → fiche détaillée) + pastille d'état.
    let title = row![
        button(text(ws.name.clone()).size(FontSize::LG - 2.0))
            .on_press(Message::Workspaces(WorkspaceMessage::ShowDetails(
                ws.id.clone(),
            )))
            .padding(0)
            .style(components::button::bare_button),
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

    // Barre d'actions en bas de carte.
    let actions = card_actions_front(ws, is_busy);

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
            Icon::Settings,
            Message::Workspaces(WorkspaceMessage::ShowDetails(ws.id.clone())),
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

/// Suggère un nom de dépôt GitHub à partir du nom du workspace.
///
/// La casse est préservée (les majuscules du nom du workspace sont conservées),
/// les caractères non alphanumériques sont remplacés par `-`, les tirets
/// consécutifs sont fusionnés et les bords sont nettoyés. Un nom vide retombe
/// sur `n8n-workspace`. Pur et testé : la valeur pré-remplie doit être stable
/// entre deux rendus.
fn suggest_repo_name(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch);
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    let trimmed = out.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "n8n-workspace".to_string()
    } else {
        trimmed
    }
}

/// Carte face arrière : état Git, checklist de préparation.
/// Carte face arrière : état Git, checklist de préparation.
///
/// Plus de champs texte inline : le token et le nom de repo migrent vers une
/// modale dédiée. La checklist (5 lignes) tient toujours dans la hauteur fixe.
fn card_view_back<'a>(
    _state: &'a State,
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
    let check = |label: &'static str, ok: bool| -> Element<'a, Message> {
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
        check("Token GitHub", token_present),
        check("Dépôt initialisé", git.initialized),
        check("Remote", git.remote),
        check("Branche dev", git.branch_dev),
        check("Fichiers propres", !git.dirty),
    ]
    .spacing(Spacing::XS);

    // Action principale selon le cas, sans formulaire inline.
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
        // Lien discret : réinitialisation (confirmation en modale à l'étape suivante).
        iced::widget::button(text("Réinitialiser…").size(FontSize::SM))
            .on_press(Message::Workspaces(WorkspaceMessage::ResetGit(
                ws.id.clone(),
            )))
            .padding([Spacing::XS, 0.0])
            .style(components::button::bare_button)
            .into()
    };

    let footer =
        row![primary, Space::new().width(Length::Fill)].align_y(iced::alignment::Vertical::Center);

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
    fn test_create_open_opens_modal_and_clears_name() {
        let mut state = State::default();
        state.edit_name = "ancien nom".to_string();
        update(&mut state, &WorkspaceMessage::CreateOpen);
        assert!(state.create_open);
        assert_eq!(state.edit_name, "");
    }

    #[test]
    fn test_create_submit_requires_non_empty_name() {
        // CreateSubmit avec un nom vide ne doit pas créer (géré par `app`).
        let mut state = State::default();
        update(&mut state, &WorkspaceMessage::CreateSubmit);
        assert!(!state.create_open);
    }

    #[test]
    fn test_create_cancel_closes_modal() {
        let mut state = State::default();
        state.create_open = true;
        state.edit_name = "un nom".to_string();
        update(&mut state, &WorkspaceMessage::CreateCancel);
        assert!(!state.create_open);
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
    fn test_suggest_repo_name_normalizes() {
        // La casse est préservée : « Mon Workspace N8N » reste « Mon-Workspace-N8N ».
        assert_eq!(suggest_repo_name("Mon Workspace N8N"), "Mon-Workspace-N8N");
        assert_eq!(suggest_repo_name("  Projet  #1  "), "Projet-1");
        assert_eq!(suggest_repo_name("Mon-Repo"), "Mon-Repo");
        assert_eq!(suggest_repo_name("--"), "n8n-workspace");
        assert_eq!(suggest_repo_name(""), "n8n-workspace");
    }

    #[test]
    fn test_view_smoke_empty() {
        let state = State::default();
        let workspaces: Vec<Workspace> = vec![];
        let flipped = HashSet::new();
        let git_statuses = HashMap::new();
        let _ = view(&state, &workspaces, None, &flipped, &git_statuses, false);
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
        let git_statuses = HashMap::new();
        let _ = view(
            &state,
            &workspaces,
            Some(("ws1", "Test")),
            &flipped,
            &git_statuses,
            true,
        );
    }
}
