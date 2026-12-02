//! Composant atomique : section de réglage.

use iced::widget::{Space, column, container, text};
use iced::{Element, Length};

use crate::ui::theme::{self, FontSize, Spacing};

/// Bloc titre + contenu sur surface.
pub fn section<'a, Message: Clone + 'static>(
    title: &'a str,
    body: Element<'a, Message>,
) -> Element<'a, Message> {
    container(
        column![
            text(title).size(FontSize::LG),
            Space::new().height(Spacing::XS),
            body,
        ]
        .spacing(Spacing::SM - 2.0),
    )
    .padding(Spacing::LG)
    .width(Length::Fill)
    .style(theme::surface)
    .into()
}
