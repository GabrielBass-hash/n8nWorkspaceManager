//! Composant atomique : toast de feedback temporaire.
//!
//! Message bref, non bloquant : l'état (timer + action) décide de l'affichage
//! et du retrait. Le toast ne porte aucune logique métier ni I/O — c'est un pur
//! présentationnel qui consomme les tokens du [`theme`](crate::ui::theme).

use iced::widget::{container, text};
use iced::widget::Column;
use iced::{Element, Length};

use crate::ui::theme::{self, FontSize, Spacing};

/// Variante sémantique d'un toast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastKind {
    /// Information neutre.
    Info,
    /// Action réussie.
    Success,
    /// Attention nécessaire.
    Warning,
    /// Échec.
    Error,
}

impl ToastKind {
    /// Couleur sémantique du toast (token, jamais une valeur en dur).
    pub fn color(self) -> iced::Color {
        match self {
            Self::Info => theme::ACCENT,
            Self::Success => theme::SUCCESS,
            Self::Warning => theme::WARNING,
            Self::Error => theme::DANGER,
        }
    }
}

/// Style du conteneur selon la variante.
pub fn toast_style(kind: ToastKind) -> container::Style {
    let base = kind.color();
    container::Style {
        background: Some(iced::Background::Color(iced::Color { a: 0.16, ..base })),
        border: iced::Border {
            color: iced::Color { a: 0.45, ..base },
            width: 1.0,
            radius: theme::Radius::PILL.into(),
        },
        text_color: Some(base),
        ..Default::default()
    }
}

/// Toast : message bref, non bloquant, avec action optionnelle (ex. « Annuler »).
pub fn toast<'a, Message: Clone + 'static>(
    kind: ToastKind,
    message: &'a str,
    action: Option<(&'a str, Message)>,
) -> Element<'a, Message> {
    let content = match action {
        Some((label, msg)) => Column::new()
            .spacing(Spacing::XS)
            .push(text(message).size(FontSize::SM).style(theme::muted_text))
            .push(if kind == ToastKind::Error {
                crate::ui::components::button::danger::<Message>(label, msg)
            } else {
                crate::ui::components::button::ghost::<Message>(label, msg)
            }),
        None => Column::new()
            .spacing(Spacing::XS)
            .push(text(message).size(FontSize::SM).style(theme::muted_text)),
    };

    container(content)
        .padding(Spacing::SM)
        .width(Length::Shrink)
        .style(move |_theme| toast_style(kind))
        .into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_toast_kinds_are_distinct() {
        assert_ne!(ToastKind::Info.color(), ToastKind::Success.color());
        assert_ne!(ToastKind::Success.color(), ToastKind::Warning.color());
        assert_ne!(ToastKind::Warning.color(), ToastKind::Error.color());
    }

    #[test]
    fn test_toast_style_has_background_per_kind() {
        assert!(toast_style(ToastKind::Info).background.is_some());
        assert!(toast_style(ToastKind::Success).background.is_some());
        assert!(toast_style(ToastKind::Warning).background.is_some());
        assert!(toast_style(ToastKind::Error).background.is_some());
    }
}
