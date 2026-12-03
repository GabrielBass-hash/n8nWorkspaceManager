//! Composant atomique : pastille d'état.

use iced::Element;
use iced::widget::{container, text};

use crate::ui::theme::{self, FontSize, Spacing};
use crate::workspaces::status::StatusTone;

/// Pastille colorée par ton.
pub fn pill<Message: Clone + 'static>(
    label: impl Into<String>,
    tone: StatusTone,
) -> Element<'static, Message> {
    container(text(label.into()).size(FontSize::XS))
        .padding([Spacing::XS + 1.0, 11.0])
        .style(theme::pill(tone))
        .into()
}

// Réexport pour `theme::Theme` implicite.

#[cfg(test)]
mod tests {
    use super::*;
    use iced::{Renderer, Theme};

    type TestElement = Element<'static, (), Theme, Renderer>;

    #[test]
    fn test_pill_renders_each_tone() {
        for tone in [
            StatusTone::Neutral,
            StatusTone::Active,
            StatusTone::Pending,
            StatusTone::Error,
        ] {
            let _: iced::Element<'static, ()> = pill("label", tone);
        }
    }
}
