//! Composant atomique : bouton avec style unifié.

use iced::widget::{Button, button, text};
use iced::{Element, Theme};

use crate::ui::components::icon;
use crate::ui::theme::{self, FontSize, Spacing};

/// Famille de style de bouton.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ButtonKind {
    /// Accent dégradé principal.
    Primary,
    /// Discret secondaire.
    Ghost,
    /// Dangereux (suppression).
    Danger,
    /// Élément de navigation.
    Nav { active: bool },
    /// Chip de filtre.
    Filter { active: bool },
    /// Sans décor.
    Bare,
}

impl ButtonKind {
    /// Fonction de style iced correspondante.
    pub fn style_fn(self) -> fn(&Theme, button::Status) -> button::Style {
        match self {
            ButtonKind::Primary => theme::primary_button,
            ButtonKind::Ghost => theme::ghost_button,
            ButtonKind::Danger => theme::danger_button,
            ButtonKind::Nav { .. } | ButtonKind::Filter { .. } | ButtonKind::Bare => bare_style,
        }
    }
}

fn bare_style(_theme: &Theme, _status: button::Status) -> button::Style {
    button::Style::default()
}

/// Style de navigation latérale.
pub fn nav_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = if active {
            iced::Background::Color(iced::Color {
                a: 0.18,
                ..theme::ACCENT
            })
        } else {
            match status {
                button::Status::Hovered => iced::Background::Color(iced::Color {
                    a: 0.9,
                    ..theme::SURFACE_HOVER
                }),
                button::Status::Pressed => iced::Background::Color(theme::SURFACE_HOVER),
                _ => iced::Background::Color(iced::Color {
                    a: 0.0,
                    ..theme::SURFACE
                }),
            }
        };
        button::Style {
            background: Some(background),
            text_color: if active { theme::TEXT } else { theme::MUTED },
            border: iced::Border {
                color: if active {
                    theme::ACCENT
                } else {
                    iced::Color {
                        a: 0.0,
                        ..theme::BORDER
                    }
                },
                width: if active { 1.0 } else { 0.0 },
                radius: theme::Radius::MD.into(),
            },
            ..Default::default()
        }
    }
}

/// Style de chip de filtre.
pub fn filter_style(active: bool) -> impl Fn(&Theme, button::Status) -> button::Style {
    move |_theme, status| {
        let background = if active {
            iced::Background::Color(iced::Color {
                a: 0.24,
                ..theme::ACCENT
            })
        } else {
            iced::Background::Color(match status {
                button::Status::Hovered => theme::SURFACE_HOVER,
                _ => theme::SURFACE,
            })
        };
        button::Style {
            background: Some(background),
            text_color: if active { theme::TEXT } else { theme::MUTED },
            border: iced::Border {
                color: if active { theme::ACCENT } else { theme::BORDER },
                width: 1.0,
                radius: theme::Radius::SM.into(),
            },
            ..Default::default()
        }
    }
}

/// Style sans décor.
pub fn bare_button(_theme: &Theme, status: button::Status) -> button::Style {
    button::Style {
        background: Some(iced::Background::Color(match status {
            button::Status::Hovered => theme::SURFACE_HOVER,
            _ => iced::Color {
                a: 0.0,
                ..theme::SURFACE
            },
        })),
        text_color: theme::TEXT,
        border: iced::Border {
            color: iced::Color {
                a: 0.0,
                ..theme::BORDER
            },
            width: 0.0,
            radius: theme::Radius::SM.into(),
        },
        ..Default::default()
    }
}

/// Bouton d'action standard avec libellé.
pub fn action<'a, Message: Clone + 'static>(
    label: &'a str,
    message: Message,
    kind: ButtonKind,
) -> Button<'a, Message> {
    let mut b = button(
        iced::widget::row![text(label).size(FontSize::SM)]
            .spacing(Spacing::SM - 2.0)
            .align_y(iced::alignment::Vertical::Center),
    )
    .on_press(message)
    .padding([Spacing::SM, Spacing::LG]);
    b = match kind {
        ButtonKind::Primary => b.style(theme::primary_button),
        ButtonKind::Ghost => b.style(theme::ghost_button),
        ButtonKind::Danger => b.style(theme::danger_button),
        ButtonKind::Bare => b.style(bare_button),
        ButtonKind::Nav { active } => b.style(nav_style(active)),
        ButtonKind::Filter { active } => b.style(filter_style(active)),
    };
    b
}

/// Bouton principal.
pub fn primary<'a, Message: Clone + 'static>(
    label: &'a str,
    message: Message,
) -> Button<'a, Message> {
    action(label, message, ButtonKind::Primary)
}

/// Bouton secondaire.
pub fn ghost<'a, Message: Clone + 'static>(
    label: &'a str,
    message: Message,
) -> Button<'a, Message> {
    action(label, message, ButtonKind::Ghost)
}

/// Bouton dangereux.
pub fn danger<'a, Message: Clone + 'static>(
    label: &'a str,
    message: Message,
) -> Button<'a, Message> {
    action(label, message, ButtonKind::Danger)
}

/// Bouton avec icône + libellé.
pub fn icon_action<'a, Message: Clone + 'static>(
    glyph: crate::ui::icons::Icon,
    label: &'a str,
    message: Message,
    kind: ButtonKind,
    color: iced::Color,
) -> Button<'a, Message> {
    let row = iced::widget::row![
        icon::<Message>(glyph, 15.0, color),
        text(label).size(FontSize::SM),
    ]
    .spacing(Spacing::SM - 1.0)
    .align_y(iced::alignment::Vertical::Center);
    let mut b = button(row)
        .on_press(message)
        .padding([Spacing::SM, Spacing::LG]);
    b = match kind {
        ButtonKind::Primary => b.style(theme::primary_button),
        ButtonKind::Ghost => b.style(theme::ghost_button),
        ButtonKind::Danger => b.style(theme::danger_button),
        ButtonKind::Bare => b.style(bare_button),
        ButtonKind::Nav { active } => b.style(nav_style(active)),
        ButtonKind::Filter { active } => b.style(filter_style(active)),
    };
    b
}

/// Re-export des styles pour usage direct `.style(button::primary)`.
/// Bouton icône compact, sans libellé.
///
/// Le glyphe est teinté à la construction ; le fond reste neutre jusqu'au
/// survol (feedback standard via bare_button). Impossible de changer la
/// couleur du glyphe au hover sans un style dédié — limitation connue.
pub fn icon_only<'a, Message: Clone + 'static>(
    glyph: crate::ui::icons::Icon,
    message: Message,
    color: iced::Color,
) -> Button<'a, Message> {
    button(icon::<Message>(glyph, 16.0, color))
        .on_press(message)
        .padding([Spacing::XS + 2.0, Spacing::SM])
        .style(bare_button)
}

pub use theme::{danger_button, ghost_button, primary_button};

/// Construit un `Element` à partir d'un bouton (confort).
pub fn into_element<'a, Message: Clone + 'static>(b: Button<'a, Message>) -> Element<'a, Message> {
    b.into()
}
