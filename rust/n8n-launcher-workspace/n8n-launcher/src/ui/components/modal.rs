//! Composant atomique : modale centrée sur scrim.

use iced::widget::{column, container};
use iced::{Element, Length};

use crate::ui::theme::{self, Spacing};

/// Superpose un contenu centré sur un scrim plein écran.
pub fn modal<'a, Message: Clone + 'static>(
    content: impl Into<Element<'a, Message>>,
    width: f32,
) -> Element<'a, Message> {
    container(
        container(content.into())
            .padding(Spacing::XXL - Spacing::XS)
            .width(Length::Fixed(width))
            .style(theme::modal_card),
    )
    .width(Length::Fill)
    .height(Length::Fill)
    .center_x(Length::Fill)
    .center_y(Length::Fill)
    .style(theme::scrim)
    .into()
}

/// Alias explicite pour construire une colonne de modale.
pub fn modal_body<'a, Message: Clone + 'static>(
    items: Vec<Element<'a, Message>>,
) -> Element<'a, Message> {
    column(items).spacing(Spacing::MD).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Renderer, Theme};

    type TestElement = Element<'static, (), Theme, Renderer>;

    #[test]
    fn test_modal_renders() {
        let content: TestElement = iced::widget::text("hello").into();
        let _ = modal(content, 400.0);
    }

    #[test]
    fn test_modal_body_renders() {
        let items: Vec<TestElement> = vec![iced::widget::text("a").into()];
        let _ = modal_body(items);
    }
}
