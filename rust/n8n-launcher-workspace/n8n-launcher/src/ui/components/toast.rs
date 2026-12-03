//! Composant atomique : toast de feedback temporaire.
//!
//! Message bref, non bloquant : l'état (timer + action) décide de l'affichage
//! et du retrait. Le toast ne porte aucune logique métier ni I/O — c'est un pur
//! présentationnel qui consomme les tokens du [`theme`](crate::ui::theme).

use iced::widget::Column;
use iced::widget::{container, text};
use iced::{Alignment, Element, Length};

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
///
/// `action` affiche un bouton secondaire à droite du message.
/// `progress` affiche une barre de compte à rebours (0.0 à 1.0) sous le message.
pub fn toast<'a, Message: Clone + 'static>(
    kind: ToastKind,
    message: &'a str,
    action: Option<(&'a str, Message)>,
    progress: Option<f32>,
) -> Element<'a, Message> {
    let mut content = Column::new()
        .spacing(Spacing::XS)
        .push(text(message).size(FontSize::SM).style(theme::muted_text));

    if let Some((label, msg)) = action {
        let btn = if kind == ToastKind::Error {
            crate::ui::components::button::danger::<Message>(label, msg)
        } else {
            crate::ui::components::button::ghost::<Message>(label, msg)
        };
        content = content.push(btn);
    }

    if let Some(p) = progress {
        content = content.push(
            container(
                container(
                    container(progress_bar(p))
                        .width(Length::Fixed(120.0))
                        .height(Length::Fixed(4.0)),
                )
                .width(Length::Fill),
            )
            .padding([Spacing::SM, 0.0]),
        );
    }

    container(content)
        .padding(Spacing::SM)
        .width(Length::Shrink)
        .align_x(Alignment::Center)
        .style(move |_theme| toast_style(kind))
        .into()
}

/// Barre de progression miniature pour le compte à rebours du toast.
fn progress_bar<'a, Message: Clone + 'static>(p: f32) -> Element<'a, Message> {
    let p = p.clamp(0.0, 1.0);
    let fill_width = 120.0 * p;

    container(
        container(text(""))
            .width(Length::Fixed(fill_width))
            .height(Length::Fixed(4.0))
            .style(move |_theme| container::Style {
                background: Some(iced::Background::Color(theme::SUCCESS)),
                border: iced::Border {
                    color: iced::Color {
                        a: 0.0,
                        ..theme::SUCCESS
                    },
                    width: 0.0,
                    radius: theme::Radius::SM.into(),
                },
                ..Default::default()
            }),
    )
    .width(Length::Fixed(120.0))
    .height(Length::Fixed(4.0))
    .style(move |_theme| container::Style {
        background: Some(iced::Background::Color(iced::Color {
            a: 0.25,
            ..theme::SUCCESS
        })),
        border: iced::Border {
            color: iced::Color {
                a: 0.0,
                ..theme::SUCCESS
            },
            width: 0.0,
            radius: theme::Radius::SM.into(),
        },
        ..Default::default()
    })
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

    #[test]
    fn test_progress_clamped() {
        // progress_bar ne doit pas paniquer avec des valeurs hors bornes.
        let _ = progress_bar::<()>(-0.5);
        let _ = progress_bar::<()>(2.0);
    }

    #[test]
    fn test_toast_smoke() {
        let _ = toast::<()>(ToastKind::Info, "hi", None, None);
        let _ = toast::<()>(ToastKind::Success, "ok", Some(("Annuler", ())), Some(0.5));
        let _ = toast::<()>(ToastKind::Error, "err", Some(("Retry", ())), Some(1.0));
    }
}
