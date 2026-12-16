//! Composant atomique : section repliable (progressive disclosure).
//!
//! Un titre cliquable qui dévoile/replie un contenu. Le state d'ouverture vit
//! dans l'écran propriétaire ; le composant ne fait que rendre.

use iced::widget::{Column, Space, button, row, svg, text};
use iced::{Element, Length, Radians, Rotation};
use std::f32::consts::PI;

use crate::ui::icons::Icon;
use crate::ui::theme::{self, FontSize, Spacing};

/// Section repliable : titre + contenu, seul le titre est cliquable.
pub fn collapsible_section<'a, Message: Clone + 'static>(
    title: &'a str,
    open: bool,
    content: Element<'a, Message>,
    on_toggle: Message,
) -> Element<'a, Message> {
    let chevron = svg::Svg::new(svg::Handle::from_memory(Icon::Chevron.bytes()))
        .width(14.0)
        .height(14.0)
        .style(theme::icon_style(theme::ACCENT))
        .rotation(if open {
            Rotation::Floating(Radians(PI))
        } else {
            Rotation::Floating(Radians(0.0))
        });

    let header = button(
        row![
            text(title)
                .size(FontSize::LG - 2.0)
                .style(theme::colored_text(theme::TEXT)),
            Space::new().width(Length::Fill),
            chevron,
        ]
        .spacing(Spacing::SM - 2.0)
        .align_y(iced::alignment::Vertical::Center),
    )
    .on_press(on_toggle)
    .padding([Spacing::SM, Spacing::SM])
    .style(crate::ui::components::button::ButtonKind::Ghost.style_fn());

    let mut content_column = Column::new().spacing(Spacing::SM - 2.0);
    content_column = content_column.push(header);
    if open {
        content_column = content_column.push(content);
    }

    content_column.into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Renderer, Theme};

    type TestElement = Element<'static, (), Theme, Renderer>;

    #[test]
    fn test_collapsible_renders_collapsed_and_open() {
        let content: TestElement = Space::new().width(Length::Fill).into();
        let _collapsed = collapsible_section("Groupe", false, content, ());
        let content_open: TestElement = Space::new().width(Length::Fill).into();
        let _open = collapsible_section("Groupe", true, content_open, ());
    }
}
