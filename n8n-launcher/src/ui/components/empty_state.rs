//! Composant atomique : état vide.

use iced::widget::{button, column, container, text};
use iced::{Element, Length};

use crate::ui::components::icon;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, FontSize, Spacing};

/// État vide explicite (pas un texte perdu).
/// `action` ajoute un bouton d'action principal en bas (ex. « Créer mon premier workspace »).
pub fn empty_state<'a, Message: Clone + 'static>(
    title: &'a str,
    subtitle: &'a str,
    action: Option<(&'a str, Message)>,
) -> Element<'a, Message> {
    let mut content = column![
        icon::<Message>(Icon::Workspaces, 42.0, theme::ACCENT),
        text(title).size(FontSize::LG),
        text(subtitle).size(FontSize::MD).style(theme::muted_text),
    ]
    .spacing(Spacing::MD)
    .align_x(iced::alignment::Horizontal::Center);

    if let Some((label, msg)) = action {
        content = content.push(
            button(text(label).size(FontSize::BASE))
                .on_press(msg)
                .padding([Spacing::SM + 2.0, Spacing::XL - 4.0])
                .style(theme::primary_button),
        );
    }

    container(content)
        .padding(Spacing::XXL)
        .width(Length::Fill)
        .align_x(iced::alignment::Horizontal::Center)
        .into()
}

// Réexport conv.
