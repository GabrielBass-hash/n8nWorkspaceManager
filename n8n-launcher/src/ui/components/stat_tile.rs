//! Composant atomique : tuile de statistique.

use iced::widget::{column, container, text};
use iced::{Element, Length};

use crate::ui::theme::{self, FontSize, Spacing};

/// Tuile numérique (total, en marche…).
pub fn stat_tile<'a, Message: Clone + 'static>(
    label: &'a str,
    value: usize,
    accent: iced::Color,
) -> Element<'a, Message> {
    container(
        column![
            text(value.to_string()).size(FontSize::TITLE - 1.0),
            text(label).size(FontSize::XS).style(theme::muted_text),
        ]
        .spacing(Spacing::XS - 2.0),
    )
    .padding([Spacing::SM + 2.0, Spacing::LG])
    .width(Length::Fixed(130.0))
    .style(move |_theme| iced::widget::container::Style {
        background: Some(iced::Background::Color(theme::SURFACE)),
        border: iced::Border {
            color: theme::BORDER,
            width: 1.0,
            radius: theme::Radius::MD.into(),
        },
        shadow: iced::Shadow {
            color: iced::Color { a: 0.13, ..accent },
            offset: iced::Vector::new(0.0, 2.0),
            blur_radius: 8.0,
        },
        ..Default::default()
    })
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Renderer, Theme};

    type TestElement = Element<'static, (), Theme, Renderer>;

    #[test]
    fn test_stat_tile_renders() {
        let content: TestElement = stat_tile("Total", 42, iced::Color::from_rgb(0.5, 0.5, 0.5));
        let _ = content;
    }
}
