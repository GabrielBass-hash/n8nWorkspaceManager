//! Écran **Workspaces** : recherche, filtres, grille responsive, modales.
//!
//! Découplage total : la vue n'appelle ni manager, ni disque, ni réseau ;
//! la sélection/filtrage pur est ici, les effets sont émis en `Message`.

use std::collections::{HashMap, HashSet};

use iced::widget::{Space, button, column, container, row, text};
use iced::{Element, Length};

use crate::app::Message;
use crate::core::models::{Workspace, WorkspaceState};
use crate::ui::components;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, Card, FontSize, Spacing};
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
    /// Id du workspace dont le nom est édité en ligne (création sample ou renommage).
    pub renaming: Option<String>,
    /// Opération réversible en attente d'annulation (action, id, état avant).
    pub last_reversible_op: Option<(WorkspaceAction, String, WorkspaceState)>,
    /// Nom saisi / sample name en cours d'édition.
    pub edit_name: String,
    /// Ids des cartes actuellement face Git (face arrière affichée).
    pub flipped: HashSet<String>,
    /// Nom de repo saisi par carte dans la config Git inline.
    pub inline_git_repo_names: HashMap<String, String>,
    /// Token GitHub saisi dans la config Git inline (réglage global).
    pub inline_git_token_input: String,
    /// Confirmation de réinitialisation Git en attente.
    pub pending_git_reset: Option<String>,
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
    /// Basculer une carte face Git / face avant.
    ToggleGit(String),
    /// Nom du repo modifié dans la config Git inline (par workspace).
    InlineGitRepoNameChanged { id: String, value: String },
    /// Token GitHub modifié dans la config Git inline.
    InlineGitTokenChanged(String),
    /// Enregistrer le token GitHub saisi dans la card.
    SubmitInlineGitToken,
    /// Configurer GitHub : `gh` CLI si présent, sinon URL pré-remplie.
    ConfigureGitHubAccess,
    /// Demander le collage du token depuis le presse-papiers.
    PasteTokenFromClipboard,
    /// Contenu du presse-papiers reçu pour le champ token inline.
    PasteInlineGitToken(Option<String>),
    /// Valider la configuration Git inline.
    SubmitInlineGitConfig { id: String, repo_name: String },
    /// Demander la réinitialisation Git (supprimer .git).
    ResetGit(String),
    /// Annuler la confirmation de réinitialisation.
    CancelGitReset,
    /// Confirmer la réinitialisation Git.
    ConfirmGitReset(String),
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
        WorkspaceMessage::ToggleGit(id) => {
            if state.flipped.contains(id) {
                state.flipped.remove(id);
            } else {
                state.flipped.insert(id.clone());
            }
        }
        WorkspaceMessage::InlineGitRepoNameChanged { id, value } => {
            state
                .inline_git_repo_names
                .insert(id.clone(), value.clone());
        }
        WorkspaceMessage::InlineGitTokenChanged(v) => {
            state.inline_git_token_input = v.clone();
        }
        WorkspaceMessage::SubmitInlineGitToken => {
            // Enregistrement géré par `app` ; la saisie n'est vidée qu'au succès
            // (dans `TokenSaved`) pour ne pas perdre le token en cas d'erreur.
        }
        WorkspaceMessage::ConfigureGitHubAccess => {
            // Décision (gh CLI ou URL pré-remplie) prise par `app`.
        }
        WorkspaceMessage::PasteTokenFromClipboard => {
            // Lecture du presse-papiers gérée par `app` (Task iced).
        }
        WorkspaceMessage::PasteInlineGitToken(content) => {
            if let Some(value) = content {
                state.inline_git_token_input = value.trim().to_string();
            }
        }
        WorkspaceMessage::SubmitInlineGitConfig { id, .. } => {
            // L'action est gérée par `app` via un Task. Créer/pousser un repo
            // annule toute réinitialisation Git en attente pour ce workspace :
            // sinon le dialogue de réinitialisation réapparaîtrait à l'écran.
            state.inline_git_repo_names.remove(id);
            state.pending_git_reset = None;
        }
        WorkspaceMessage::ResetGit(id) => {
            state.pending_git_reset = Some(id.clone());
        }
        WorkspaceMessage::CancelGitReset => {
            state.pending_git_reset = None;
        }
        WorkspaceMessage::ConfirmGitReset(_) => {
            state.pending_git_reset = None;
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
        page = page.push(grid(state, cards, flipped, git_statuses, token_present));
    }

    let _ = pending_delete; // modale de suppression gérée par `overlay`, hors scrollable
    page.into()
}

/// Modale à empiler hors scrollable (sur un `stack`), si présente.
pub fn overlay<'a>(
    _state: &'a State,
    _workspaces: &'a [Workspace],
    _flipped: &'a HashSet<String>,
    _git_statuses: &'a HashMap<String, GitCardStatus>,
    _token_present: bool,
    pending_delete: Option<(&'a str, &'a str)>,
) -> Option<Element<'a, Message>> {
    // Modale de suppression.
    if let Some((id, name)) = pending_delete {
        return Some(delete_modal(id, name));
    }
    None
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
                // Centrer chaque carte (largeur fixe) dans sa cellule de grille.
                r = r.push(
                    container(card_view(state, c.ws, flipped, git_statuses, token_present))
                        .width(Length::Fill)
                        .center_x(Card::WIDTH),
                );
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

/// Carte face avant : nom, pastille de cycle de vie, bouton Git.
fn card_view_front<'a>(state: &'a State, ws: &'a Workspace) -> Element<'a, Message> {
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
        // Bouton Git : toujours visible dans l'en-tête (permet de configurer Git via le flip).
        let git_button: Element<'a, Message> = button(
            iced::widget::row![
                components::icon::<Message>(Icon::Git, 14.0, theme::ACCENT),
                text("Git").size(FontSize::SM),
            ]
            .spacing(Spacing::SM - 1.0)
            .align_y(iced::alignment::Vertical::Center),
        )
        .on_press(Message::Workspaces(WorkspaceMessage::ToggleGit(
            ws.id.clone(),
        )))
        .padding([Spacing::XS, Spacing::SM])
        .style(components::button::ghost_button)
        .into();

        column![
            row![
                button(text(ws.name.clone()).size(FontSize::LG))
                    .on_press(Message::Workspaces(WorkspaceMessage::Rename(ws.id.clone())))
                    .padding([Spacing::SM - 2.0, 0.0])
                    .style(components::button::bare_button),
                Space::new().width(Length::Fill),
                status_pill,
                git_button,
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
            .spacing(Spacing::SM)
            .align_y(iced::alignment::Vertical::Center),
            text(status::summary_line(ws))
                .size(FontSize::SM - 1.0)
                .style(theme::muted_text),
        ]
        .spacing(Spacing::SM - 2.0)
    };

    // Le clic sur le corps de la carte (hors bouton nom) lance le workspace
    // au double-clic ; le bouton nom interne consomme ses propres clics pour
    // le renommage et ne remonte pas vers le bouton carte.
    let body = column![title].spacing(Spacing::LG - 2.0);
    let button_content = button(body)
        .width(Length::Fill)
        .padding([Spacing::SM - 2.0, 0.0])
        .style(components::button::bare_button)
        .on_press(Message::Workspaces(WorkspaceMessage::CardClicked(
            ws.id.clone(),
        )));
    let centered = container(button_content)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill);
    // Taille fixe : largeur réduite (portrait) et hauteur identique quelle que
    // soit la face affichée, pour qu'il n'y ait aucun saut de taille au flip.
    components::card::<Message>(centered)
        .width(Length::Fixed(Card::WIDTH))
        .height(Length::Fixed(Card::HEIGHT))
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

    // En-tête : retour à gauche, pastille d'état à droite.
    let header = row![back, Space::new().width(Length::Fill), pill,]
        .align_y(iced::alignment::Vertical::Center)
        .spacing(Spacing::SM);

    // Helper pour créer une ligne de checklist.
    let check = |label: &'static str, ok: bool| -> Element<'a, Message> {
        let mark = if ok { "✓" } else { "○" };
        let color = if ok { theme::SUCCESS } else { theme::MUTED };
        row![
            text(mark)
                .size(FontSize::SM)
                .style(theme::colored_text(color)),
            text(label).size(FontSize::SM),
        ]
        .spacing(Spacing::XS)
        .into()
    };

    // CAS 1: Token manquant + pas initialisé → UI inline pour configurer token.
    // CAS 2: Token OK + pas initialisé → UI inline pour initialiser repo.
    // CAS 3: Initialisé → Checklist + reset.
    let content = if !git.initialized && !token_present {
        // CAS 1: Token GitHub manquant → configuration en une action (gh CLI
        // si présent, sinon page GitHub pré-remplie) + repli manuel.
        column![
            header,
            text("Configurer GitHub")
                .size(FontSize::MD)
                .style(theme::muted_text),
            Space::new().height(Spacing::XS),
            text("Un token GitHub est requis pour créer le dépôt et pousser les workflows (droits `repo`, `workflow`, `read:org`).")
                .size(FontSize::SM)
                .style(theme::muted_text),
            Space::new().height(Spacing::MD),
            components::button::primary::<Message>(
                "Configurer GitHub",
                Message::Workspaces(WorkspaceMessage::ConfigureGitHubAccess),
            ),
            Space::new().height(Spacing::LG),
            text("Ou collez directement votre token :")
                .size(FontSize::SM)
                .style(theme::muted_text),
            row![
                components::input::input(
                    "ghp_…",
                    &state.inline_git_token_input,
                    |v| Message::Workspaces(WorkspaceMessage::InlineGitTokenChanged(v)),
                )
                .secure(true)
                .width(Length::Fill),
                components::button::ghost::<Message>(
                    "Coller",
                    Message::Workspaces(WorkspaceMessage::PasteTokenFromClipboard),
                ),
            ]
            .spacing(Spacing::SM)
            .align_y(iced::alignment::Vertical::Center),
            Space::new().height(Spacing::SM),
            components::button::primary::<Message>(
                "Enregistrer le token",
                Message::Workspaces(WorkspaceMessage::SubmitInlineGitToken),
            ),
            Space::new().height(Spacing::LG),
        ]
        .spacing(Spacing::SM)
    } else if !git.initialized && token_present {
        // CAS 2: Token OK, pas encore initialisé.
        // - Remote déjà configuré → on réutilise, pas de nom à saisir.
        // - Aucun remote → on demande un nom pour créer le dépôt GitHub.
        let has_remote = git.remote;
        let repo_name = state
            .inline_git_repo_names
            .get(&ws.id)
            .cloned()
            .unwrap_or_else(|| suggest_repo_name(&ws.name));

        let subtitle = if has_remote {
            "Un remote est déjà configuré. Le dépôt local va être initialisé et poussé."
        } else {
            "Les workflows seront versionnés sur la branche `dev` et poussés vers GitHub."
        };

        let mut body = column![
            header,
            text("Initialiser le dépôt Git")
                .size(FontSize::MD)
                .style(theme::muted_text),
            Space::new().height(Spacing::XS),
            text(subtitle).size(FontSize::SM).style(theme::muted_text),
        ]
        .spacing(Spacing::SM);

        if !has_remote {
            body = body
                .push(Space::new().height(Spacing::MD))
                .push(
                    text("Nom du repo GitHub")
                        .size(FontSize::SM)
                        .style(theme::muted_text),
                )
                .push(
                    components::input::input("mon-repo-n8n", &repo_name, |v| {
                        Message::Workspaces(WorkspaceMessage::InlineGitRepoNameChanged {
                            id: ws.id.clone(),
                            value: v,
                        })
                    })
                    .width(Length::Fill),
                );
        }

        let action_label = if has_remote {
            "Initialiser et pousser"
        } else {
            "Créer le repo et pousser"
        };

        body.push(Space::new().height(Spacing::SM))
            .push(components::button::primary::<Message>(
                action_label,
                Message::Workspaces(WorkspaceMessage::SubmitInlineGitConfig {
                    id: ws.id.clone(),
                    repo_name: repo_name.trim().to_string(),
                }),
            ))
            .push(Space::new().height(Spacing::LG))
    } else {
        // CAS 3: Initialisé → Checklist + reset.
        // Quand une réinitialisation est en attente pour ce workspace, on affiche
        // la confirmation en ligne sur la carte (pas de modale) : le reste de
        // l'UI (suppression, ouverture) suit la même logique.
        let reset_pending = state.pending_git_reset.as_deref() == Some(ws.id.as_str());

        let checklist = column![
            check("Dépôt initialisé", git.initialized),
            check("Remote", git.remote),
            check("Branche dev", git.branch_dev),
            check("Token", token_present),
            check("Fichiers propres", !git.dirty),
        ]
        .spacing(Spacing::XS);

        if reset_pending {
            column![
                header,
                text("Réinitialiser Git ?")
                    .size(FontSize::MD)
                    .style(theme::muted_text),
                text(format!(
                    "Cela supprimera le dépôt Git (.git) de « {} ». L'historique local sera perdu.\nLes workflows exportés dans n8nPipelines/ restent sur le disque.",
                    ws.name
                ))
                .size(FontSize::SM)
                .style(theme::muted_text),
                Space::new().height(Spacing::SM),
                row![
                    components::button::ghost::<Message>(
                        "Annuler",
                        Message::Workspaces(WorkspaceMessage::CancelGitReset)
                    ),
                    components::button::danger::<Message>(
                        "Réinitialiser",
                        Message::Workspaces(WorkspaceMessage::ConfirmGitReset(ws.id.clone())),
                    ),
                ]
                .spacing(Spacing::MD - 2.0)
                .align_y(iced::alignment::Vertical::Center),
                Space::new().height(Spacing::LG),
            ]
            .spacing(Spacing::SM)
        } else {
            column![
                header,
                text("Préparation Git")
                    .size(FontSize::MD)
                    .style(theme::muted_text),
                checklist,
                Space::new().height(Spacing::SM),
                components::button::danger::<Message>(
                    "Réinitialiser Git…",
                    Message::Workspaces(WorkspaceMessage::ResetGit(ws.id.clone())),
                ),
                Space::new().height(Spacing::LG),
            ]
            .spacing(Spacing::SM)
        }
    };

    // La flèche « ← » (dans `content`) ramène à la face avant. On n'enveloppe
    // pas la carte dans un bouton : les champs de saisie et les boutons de la
    // face arrière doivent recevoir leurs propres clics sans flipper la carte.
    let centered = container(content)
        .width(Length::Fill)
        .height(Length::Fill)
        .center_x(Length::Fill)
        .center_y(Length::Fill);
    // Taille fixe : identique à la face avant pour qu'il n'y ait aucun saut
    // de taille au flip Git.
    components::card::<Message>(centered)
        .width(Length::Fixed(Card::WIDTH))
        .height(Length::Fixed(Card::HEIGHT))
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
    fn test_inline_git_token_stored_on_change() {
        let mut state = State::default();
        update(
            &mut state,
            &WorkspaceMessage::InlineGitTokenChanged("ghp_secret".to_string()),
        );
        assert_eq!(state.inline_git_token_input, "ghp_secret");
        // Le vidage n'a lieu qu'au succès de l'enregistrement (côté `app`).
        update(&mut state, &WorkspaceMessage::SubmitInlineGitToken);
        assert_eq!(state.inline_git_token_input, "ghp_secret");
    }

    #[test]
    fn test_paste_inline_git_token_trims_and_ignores_none() {
        let mut state = State::default();
        // Contenu de presse-papiers : espaces/retours à la ligne parasites.
        update(
            &mut state,
            &WorkspaceMessage::PasteInlineGitToken(Some("  ghp_collé\n".to_string())),
        );
        assert_eq!(state.inline_git_token_input, "ghp_collé");
        // Presse-papiers vide / inaccessible : la saisie courante est conservée.
        update(&mut state, &WorkspaceMessage::PasteInlineGitToken(None));
        assert_eq!(state.inline_git_token_input, "ghp_collé");
    }

    #[test]
    fn test_inline_git_repo_name_stored_per_workspace_and_cleared_on_submit() {
        let mut state = State::default();
        update(
            &mut state,
            &WorkspaceMessage::InlineGitRepoNameChanged {
                id: "ws-1".to_string(),
                value: "repo-un".to_string(),
            },
        );
        update(
            &mut state,
            &WorkspaceMessage::InlineGitRepoNameChanged {
                id: "ws-2".to_string(),
                value: "repo-deux".to_string(),
            },
        );
        assert_eq!(
            state.inline_git_repo_names.get("ws-1").map(String::as_str),
            Some("repo-un")
        );
        assert_eq!(
            state.inline_git_repo_names.get("ws-2").map(String::as_str),
            Some("repo-deux")
        );
        update(
            &mut state,
            &WorkspaceMessage::SubmitInlineGitConfig {
                id: "ws-1".to_string(),
                repo_name: "repo-un".to_string(),
            },
        );
        assert!(!state.inline_git_repo_names.contains_key("ws-1"));
        assert!(state.inline_git_repo_names.contains_key("ws-2"));
    }

    #[test]
    fn test_submit_inline_git_config_clears_pending_git_reset() {
        let mut state = State::default();
        // Une réinitialisation Git est en attente pour ce workspace.
        update(&mut state, &WorkspaceMessage::ResetGit("ws-1".to_string()));
        assert_eq!(state.pending_git_reset.as_deref(), Some("ws-1"));
        // L'utilisateur choisit plutôt de créer/pousser le repo :
        // l'attente de réinitialisation doit être levée.
        update(
            &mut state,
            &WorkspaceMessage::SubmitInlineGitConfig {
                id: "ws-1".to_string(),
                repo_name: "mon-repo".to_string(),
            },
        );
        assert_eq!(state.pending_git_reset, None);
        assert!(!state.inline_git_repo_names.contains_key("ws-1"));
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
