//! Coquille applicative : en-tête, contenu, pied de page.
//!
//! Pure présentation ; aucune logique métier. Les écrans vivent dans
//! `screens`, les règles dans `workspaces::status`.

use iced::widget::{Space, button, column, container, row, scrollable, stack, text};
use iced::{Element, Length};

use crate::app::{LauncherState, Message, status_line};
use crate::ui::components;
use crate::ui::screens::{self, Screen};
use crate::ui::theme::{self, FontSize, Spacing};

/// Fenêtre complète (zone principale + modales).
pub fn view(state: &LauncherState) -> Element<'_, Message> {
    let main = column![header(state), content(state), footer(state)]
        .spacing(0)
        .width(Length::Fill);
    container(main)
        .width(Length::Fill)
        .height(Length::Fill)
        .style(theme::app_background)
        .into()
}

// --- En-tête -----------------------------------------------------------------

fn header(state: &LauncherState) -> Element<'_, Message> {
    let (title, subtitle) = match state.screen {
        Screen::Workspaces => (
            "Vos workspaces",
            "Gérez vos instances n8n isolées, leur base et leur synchronisation.",
        ),
        Screen::WorkspaceDetail => (
            "Détail du workspace",
            "Git, CI, base de données et serveur distant.",
        ),
        Screen::Journal => (
            "Journal",
            "Événements récents du lanceur et des workspaces.",
        ),
        Screen::Settings => ("Réglages", "Identité, token GitHub et mises à jour."),
    };

    let heading = column![
        text(title).size(FontSize::DISPLAY),
        text(subtitle).size(FontSize::MD).style(theme::muted_text),
    ]
    .spacing(Spacing::XS);

    let action: Element<'_, Message> =
        if matches!(state.screen, Screen::Workspaces | Screen::WorkspaceDetail) {
            // Pas de bouton "Nouveau" dans l'en-tête : le clic sur l'espace vide
            // (état vide) crée directement une carte avec le sample name. La fiche
            // détaillée porte son propre bouton « Retour ».
            Space::new().width(0.0).into()
        } else {
            let msg = if state.screen == Screen::Journal {
                Message::Journal(screens::journal::JournalMessage::Refresh)
            } else {
                Message::Settings(screens::settings::SettingsMessage::CheckUpdates)
            };
            button(text("Actualiser").size(FontSize::MD))
                .on_press(msg)
                .padding([Spacing::MD - 1.0, Spacing::LG])
                .style(theme::ghost_button)
                .into()
        };

    let top = row![heading, Space::new().width(Length::Fill), action]
        .spacing(Spacing::XL - 4.0)
        .align_y(iced::alignment::Vertical::Center);

    let controls: Element<'_, Message> = if state.screen == Screen::Workspaces {
        // Les contrôles recherche/filtres/compteurs vivent dans l'écran.
        Space::new().height(0).into()
    } else {
        Space::new().height(0).into()
    };

    container(column![top, controls].spacing(Spacing::LG + 2.0))
        .padding([Spacing::XL, Spacing::PAGE_X])
        .into()
}

// --- Contenu -----------------------------------------------------------------

fn content(state: &LauncherState) -> Element<'_, Message> {
    let inner: Element<'_, Message> = match state.screen {
        Screen::Workspaces => {
            // Recherche/filtres/compteurs + grille + modales dans l'écran.
            screens::workspaces::view(
                &state.workspaces_screen,
                &state.workspaces,
                pending_delete(state),
                &state.workspaces_screen.flipped,
                &state.git_statuses,
                state.token_present,
            )
        }
        Screen::WorkspaceDetail => screens::workspace_detail::view(&state.workspace_detail),
        Screen::Journal => screens::journal::view(&state.journal),
        Screen::Settings => screens::settings::view(&state.settings),
    };

    let base = stack![
        // Bouton invisible de fond : capte les clics sur le vide de l'écran
        // pour la détection de double-clic (création directe). Les clics sur
        // une carte ou un bouton sont consommés par cet élément et ne
        // remontent pas ici.
        button(text(""))
            .width(Length::Fill)
            .height(Length::Fill)
            .on_press(Message::MousePressed)
            .style(theme::button_invisible),
        scrollable(
            container(inner)
                .width(Length::Fill)
                .padding([Spacing::PAGE_Y, Spacing::PAGE_X]),
        )
        .id(crate::ui::ids::wid(crate::ui::ids::CONTENT_SCROLL))
        .height(Length::Fill),
    ];

    // Les modales s'empilent HORS du scrollable (sinon contenu comprimé).
    if state.screen == Screen::Workspaces
        && let Some(overlay) = screens::workspaces::overlay(
            &state.workspaces_screen,
            &state.workspaces,
            &state.workspaces_screen.flipped,
            &state.git_statuses,
            state.token_present,
            pending_delete(state),
        )
    {
        return iced::widget::stack![base, overlay].into();
    }
    base.into()
}

fn pending_delete(state: &LauncherState) -> Option<(&str, &str)> {
    let id = state.workspaces_screen.pending_delete.as_deref()?;
    let name = state
        .workspaces
        .iter()
        .find(|ws| ws.id == id)
        .map(|ws| ws.name.as_str())
        .unwrap_or(id);
    Some((id, name))
}

// --- Pied de page ------------------------------------------------------------

fn footer(state: &LauncherState) -> Element<'_, Message> {
    let notice: Element<'_, Message> = match &state.notice {
        Some(notice) => components::toast::<Message>(
            if notice.error {
                components::toast::ToastKind::Error
            } else {
                components::toast::ToastKind::Success
            },
            &notice.text,
            notice.action.as_ref().map(|m| ("Annuler", m.clone())),
            None,
        ),
        None => text("Prêt")
            .size(FontSize::SM - 1.0)
            .style(theme::muted_text)
            .into(),
    };

    container(
        row![
            text(status_line(state))
                .size(FontSize::SM - 1.0)
                .style(theme::muted_text),
            Space::new().width(Length::Fill),
            notice,
        ]
        .spacing(Spacing::LG)
        .align_y(iced::alignment::Vertical::Center),
    )
    .padding([Spacing::SM + 1.0, Spacing::PAGE_X])
    .style(theme::footer)
    .into()
}

// silence import unused if screens change
