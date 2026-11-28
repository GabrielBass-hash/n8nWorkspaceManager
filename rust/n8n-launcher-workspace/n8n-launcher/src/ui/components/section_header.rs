//! Composant atomique : en-tête de section.

use iced::widget::{column, text};
use iced::Element;

use crate::ui::theme::{self, FontSize, Spacing};

/// Titre fort + sous-titre atténué.
pub fn section_header<'a, Message: Clone + 'static>(title: &'a str, subtitle: &'a str) -> Element<'a, Message> {
    column![
        text(title).size(FontSize::TITLE),
        text(subtitle).size(FontSize::MD).style(theme::muted_text),
    ]
    .spacing(Spacing::XS)
    .into()
}
