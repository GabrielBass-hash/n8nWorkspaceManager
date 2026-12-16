//! Composant atomique : badge (feature on/off).

use iced::widget::{container, row, text};
use iced::{Element, Theme};

use crate::ui::components::icon;
use crate::ui::icons::Icon;
use crate::ui::theme::{self, FontSize, Spacing};

/// Badge compact icône + libellé, état actif/inactif.
pub fn badge<'a, Message: Clone + 'static>(
    glyph: Icon,
    label: &'a str,
    enabled: bool,
) -> Element<'a, Message> {
    let color = if enabled {
        theme::MUTED
    } else {
        theme::DISABLED
    };
    container(
        row![
            icon::<Message>(glyph, FontSize::SM - 1.0, color),
            text(label)
                .size(FontSize::XS)
                .style(theme::colored_text(color)),
        ]
        .spacing(Spacing::XS + 1.0),
    )
    .padding([Spacing::XS + 1.0, Spacing::SM])
    .style(badge_style)
    .into()
}

fn badge_style(_theme: &Theme) -> iced::widget::container::Style {
    iced::widget::container::Style {
        background: Some(iced::Background::Color(iced::Color {
            a: 0.8,
            ..theme::SIDEBAR
        })),
        border: iced::Border {
            color: theme::BORDER,
            width: 1.0,
            radius: theme::Radius::SM.into(),
        },
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_badge_smoke() {
        let _: Element<'static, ()> = badge(Icon::Git, "Git", true);
        let _: Element<'static, ()> = badge(Icon::Git, "Git", false);
    }
}
