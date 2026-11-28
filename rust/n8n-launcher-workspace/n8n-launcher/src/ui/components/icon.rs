//! Composant atomique : icône vectorielle teintée.

use iced::{Color, Element};

use crate::ui::icons::{self, Icon};
use crate::ui::theme;

/// Icône colorée, dans bouton ou en-tête.
pub fn icon<Message: Clone + 'static>(
    name: Icon,
    size: f32,
    color: Color,
) -> Element<'static, Message> {
    icons::icon(name, size)
        .style(theme::icon_style(color))
        .into()
}
