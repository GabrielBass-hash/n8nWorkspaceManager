//! Composant atomique : ligne libellé + valeur.

use iced::widget::{row, text};
use iced::{Element, Length};

use crate::ui::theme::{self, FontSize, Spacing};

/// « libellé discret + valeur » pour panneaux.
pub fn labeled<'a, Message: Clone + 'static>(
    label: &'a str,
    value: impl Into<String>,
) -> Element<'a, Message> {
    row![
        text(label)
            .size(FontSize::MD)
            .width(Length::Fixed(110.0))
            .style(theme::muted_text),
        text(value.into()).size(FontSize::MD),
    ]
    .spacing(Spacing::MD - 2.0)
    .into()
}
