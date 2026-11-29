//! Coquille applicative : barre latérale, en-tête, contenu, pied de page.
//!
//! Pure présentation ; aucune logique métier. Les écrans vivent dans
//! `screens`, les règles dans `workspaces::status`.

use iced::widget::{button, column, container, row, rule, scrollable, text, Space};
use iced::{Element, Length};

use crate::app::{status_line, LauncherState, Message};
use crate::ui::components;
use crate::ui::icons::Icon;
use crate::ui::screens::{self, Screen};
use crate::ui::theme::{self, FontSize, Spacing};

/// Fenêtre complète (barre latérale + zone principale + modales).
pub fn view(state: &LauncherState) -> Element<'_, Message> {
    let main = column![header(state), content(state), footer(state)].spacing(0).width(Length::Fill);
    let shell = row![sidebar(state), main].spacing(0);
    container(shell).width(Length::Fill).height(Length::Fill).style(theme::app_background).into()
}

// --- Barre latérale ----------------------------------------------------------

fn sidebar(state: &LauncherState) -> Element<'_, Message> {
    let brand = row![
        components::icon::<Message>(Icon::Logo, FontSize::XL + 9.0, theme::ACCENT),
        column![
            text("n8n-launcher").size(FontSize::LG),
            text("Workspace manager").size(FontSize::XS).style(theme::muted_text),
        ]
        .spacing(0),
    ]
    .spacing(Spacing::MD - 2.0)
    .align_y(iced::alignment::Vertical::Center);

    let nav_items = [
        (Icon::Workspaces, "Workspaces", Screen::Workspaces),
        (Icon::Journal, "Journal", Screen::Journal),
        (Icon::Settings, "Réglages", Screen::Settings),
    ];

    let mut nav = column![brand].spacing(Spacing::SM - 2.0).padding([Spacing::XL + 4.0 - 2.0, FontSize::BASE]);
    nav = nav.push(Space::new().height(Spacing::LG + 2.0));
    for (icon, label, target) in nav_items {
        let active = state.screen == target;
        let color = if active { theme::ACCENT } else { theme::MUTED };
        let nav_id = match target {
            Screen::Workspaces => crate::ui::ids::NAV_WORKSPACES,
            Screen::Journal => crate::ui::ids::NAV_JOURNAL,
            Screen::Settings => crate::ui::ids::NAV_SETTINGS,
        };
        nav = nav.push(
            container(
                button(
                    row![
                        components::icon::<Message>(icon, FontSize::BASE + 2.0, color),
                        text(label).size(FontSize::BASE),
                    ]
                    .spacing(Spacing::MD)
                    .align_y(iced::alignment::Vertical::Center),
                )
                .on_press(Message::Navigate(target))
                .width(Length::Fill)
                .padding([Spacing::MD - 1.0, Spacing::MD])
                .style(components::button::nav_style(active)),
            )
            .id(nav_id),
        );
    }

    let footer = column![
        rule::horizontal(1).style(theme::rule),
        text(format!("version {}", state.settings.update_current)).size(FontSize::XS).style(theme::muted_text),
        text(state.status.clone()).size(FontSize::XS).style(theme::muted_text),
    ]
    .spacing(Spacing::SM - 2.0);

    let column = column![nav, Space::new().height(Length::Fill), container(footer).padding([0.0, FontSize::BASE])]
        .width(Length::Fixed(theme::Spacing::SIDEBAR_WIDTH))
        .height(Length::Fill);
    container(column).style(theme::sidebar).into()
}

// --- En-tête -----------------------------------------------------------------

fn header(state: &LauncherState) -> Element<'_, Message> {
    let (title, subtitle) = match state.screen {
        Screen::Workspaces => ("Vos workspaces", "Gérez vos instances n8n isolées, leur base et leur synchronisation."),
        Screen::Journal => ("Journal", "Événements récents du lanceur et des workspaces."),
        Screen::Settings => ("Réglages", "Identité, token GitHub et mises à jour."),
    };

    let heading = column![
        text(title).size(FontSize::DISPLAY),
        text(subtitle).size(FontSize::MD).style(theme::muted_text),
    ]
    .spacing(Spacing::XS);

    let action: Element<'_, Message> = if state.screen == Screen::Workspaces {
        components::button::icon_action::<Message>(
            Icon::Plus,
            "Nouveau",
            Message::Workspaces(screens::workspaces::WorkspaceMessage::NewWorkspace),
            components::button::ButtonKind::Primary,
            theme::ON_ACCENT,
        )
        .into()
    } else {
        let msg = if state.screen == Screen::Journal {
            Message::Journal(screens::journal::JournalMessage::Refresh)
        } else {
            Message::Settings(screens::settings::SettingsMessage::CheckUpdates)
        };
        button(text("Actualiser").size(FontSize::MD)).on_press(msg).padding([Spacing::MD - 1.0, Spacing::LG]).style(theme::ghost_button).into()
    };

    let top = row![heading, Space::new().width(Length::Fill), action].spacing(Spacing::XL - 4.0).align_y(iced::alignment::Vertical::Center);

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
                &state.workspaces_screen.busy,
                pending_delete(state),
            )
        }
        Screen::Journal => screens::journal::view(&state.journal),
        Screen::Settings => screens::settings::view(&state.settings),
    };

    let base = scrollable(container(inner).width(Length::Fill).padding([Spacing::PAGE_Y, Spacing::PAGE_X]))
        .id(crate::ui::ids::wid(crate::ui::ids::CONTENT_SCROLL))
        .height(Length::Fill);

    // Les modales s'empilent HORS du scrollable (sinon contenu comprimé).
    if state.screen == Screen::Workspaces {
        if let Some(overlay) = screens::workspaces::overlay(
            &state.workspaces_screen,
            &state.workspaces,
            pending_delete(state),
        ) {
            return iced::widget::stack![base, overlay].into();
        }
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
            if notice.error { components::toast::ToastKind::Error } else { components::toast::ToastKind::Success },
            &notice.text,
            notice.action.as_ref().map(|m| ("Annuler", m.clone())),
            None,
        ),
        None => text("Prêt").size(FontSize::SM - 1.0).style(theme::muted_text).into(),
    };

    container(
        row![
            text(status_line(state)).size(FontSize::SM - 1.0).style(theme::muted_text),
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