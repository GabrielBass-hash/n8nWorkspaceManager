//! Composant atomique : en-tête de section.

use iced::Element;
use iced::widget::{column, text};

use crate::ui::theme::{self, FontSize, Spacing};

/// Titre fort + sous-titre atténué.
pub fn section_header<'a, Message: Clone + 'static>(
    title: &'a str,
    subtitle: &'a str,
) -> Element<'a, Message> {
    column![
        text(title).size(FontSize::TITLE),
        text(subtitle).size(FontSize::MD).style(theme::muted_text),
    ]
    .spacing(Spacing::XS)
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Renderer, Theme};

    type TestElement = Element<'static, (), Theme, Renderer>;

    #[test]
    fn test_section_header_renders() {
        let content: TestElement = section_header("Titre", "Sous-titre");
        let _ = content;
    }
}
