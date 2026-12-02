//! Composant atomique : carte.

use iced::widget::{Container, container};
use iced::{Element, Length, Theme};

use crate::ui::theme::Spacing;

/// Carte style « surface » avec bordure + ombre.
pub fn card<'a, Message>(
    content: impl Into<Element<'a, Message>>,
) -> Container<'a, Message, Theme> {
    container(content.into())
        .padding(Spacing::LG)
        .width(Length::Fill)
        .style(crate::ui::theme::card)
}

/// Carte modale de largeur définie.
pub fn card_fixed<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    width: f32,
) -> Container<'a, Message, Theme> {
    container(content.into())
        .padding(Spacing::XL)
        .width(Length::Fixed(width))
        .style(crate::ui::theme::modal_card)
}

/// Panneau simple.
pub fn panel<'a, Message>(
    content: impl Into<Element<'a, Message>>,
) -> Container<'a, Message, Theme> {
    container(content.into())
        .padding(Spacing::LG)
        .width(Length::Fill)
        .style(crate::ui::theme::surface)
}
