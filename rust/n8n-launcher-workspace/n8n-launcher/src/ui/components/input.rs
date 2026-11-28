//! Composant atomique : champ de saisie.

use iced::widget::text_input::{TextInput};
use iced::Length;

use crate::ui::theme::{self, FontSize, Spacing};

/// Champ texte standard.
pub fn input<'a, Message: Clone + 'static>(
    placeholder: &str,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
) -> TextInput<'a, Message> {
    iced::widget::text_input(placeholder, value)
        .on_input(on_input)
        .size(FontSize::BASE)
        .padding(Spacing::SM + 3.0)
        .style(theme::input_style)
}

/// Champ texte pleine largeur.
pub fn input_fill<'a, Message: Clone + 'static>(
    placeholder: &str,
    value: &str,
    on_input: impl Fn(String) -> Message + 'a,
) -> TextInput<'a, Message> {
    input(placeholder, value, on_input).width(Length::Fill)
}
