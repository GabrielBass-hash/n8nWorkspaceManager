//! Composant atomique : état vide.

use iced::widget::{column, container, text};
use iced::{Element, Length};

use crate::ui::components::icon;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, FontSize, Spacing};

/// État vide explicite (pas un texte perdu).
pub fn empty_state<'a, Message: Clone + 'static>(title: &'a str, subtitle: &'a str) -> Element<'a, Message> {
    container(
        column![
            icon::<Message>(Icon::Workspaces, 42.0, theme::ACCENT),
            text(title).size(FontSize::LG),
            text(subtitle).size(FontSize::MD).style(theme::muted_text),
        ]
        .spacing(Spacing::MD)
        .align_x(iced::alignment::Horizontal::Center),
    )
    .padding(Spacing::XXL)
    .width(Length::Fill)
    .align_x(iced::alignment::Horizontal::Center)
    .into()
}

// Réexport conv.