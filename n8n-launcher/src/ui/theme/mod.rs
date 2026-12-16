//! Palette et styles d'application.
//!
//! Toutes les couleurs vivent ici et **nulle part ailleurs** ; les vues
//! n'instancient jamais `Color::from_rgb`. Les fonctions de style sont pures
//! et lisibles par iced à chaque rendu sans état global.

use iced::theme::Palette;
use iced::widget::{button, container, svg, text_input};
use iced::{Background, Color, Gradient, Shadow, Theme};

pub mod browser;
pub mod tokens;

pub use iced::color;

use crate::workspaces::status::StatusTone;

// --- Palette sombre (moderne) ------------------------------------------------

/// Fond général.
pub const BG: Color = color!(0x0B1020);
/// Fond de la barre latérale.
pub const SIDEBAR: Color = color!(0x0E1424);
/// Surface des cartes/panneaux.
pub const SURFACE: Color = color!(0x141B2E);
/// Surface au survol.
pub const SURFACE_HOVER: Color = color!(0x1B2440);
/// Bordure subtile.
pub const BORDER: Color = color!(0x24304D);
/// Texte principal.
pub const TEXT: Color = color!(0xE8ECF8);
/// Texte secondaire.
pub const MUTED: Color = color!(0x93A0BD);
/// Accent primaire.
pub const ACCENT: Color = color!(0x7C6CF6);
/// Accent secondaire (dégradé).
pub const ACCENT_2: Color = color!(0xA855F7);
/// Succès / actif.
pub const SUCCESS: Color = color!(0x34D399);
/// Transitoire / attention.
pub const WARNING: Color = color!(0xFBBF24);
/// Erreur / danger.
pub const DANGER: Color = color!(0xF87171);
/// Neutre.
pub const NEUTRAL: Color = color!(0x64748B);
/// Texte inactif / désactivé.
pub const DISABLED: Color = color!(0x4B5570);
/// Placeholder d'entrée.
pub const PLACEHOLDER: Color = color!(0x6B7796);
/// Scrim de modale.
pub const SCRIM: Color = color!(0x05080F, 0.78);
/// Texte sur accent.
pub const ON_ACCENT: Color = Color::WHITE;

/// Re-exports des tokens purs.
pub use tokens::{Breakpoint, FontSize, Modal, Radius, Spacing};

/// Construit le thème applicatif à partir de notre palette.
pub fn theme() -> Theme {
    Theme::custom(
        "n8n-launcher premium".to_string(),
        Palette {
            background: BG,
            text: TEXT,
            primary: ACCENT,
            success: SUCCESS,
            warning: WARNING,
            danger: DANGER,
        },
    )
}

/// Couleur d'un ton d'état ; la vue ne décide jamais de cette correspondance.
pub fn tone_color(tone: StatusTone) -> Color {
    match tone {
        StatusTone::Neutral => NEUTRAL,
        StatusTone::Active => SUCCESS,
        StatusTone::Pending => WARNING,
        StatusTone::Error => DANGER,
    }
}

/// Dégradé d'accent du bouton principal.
pub fn accent_background() -> Background {
    let linear = iced::gradient::Linear::new(0.35_f32)
        .add_stop(0.0, ACCENT)
        .add_stop(1.0, ACCENT_2);
    Background::Gradient(Gradient::Linear(linear))
}

/// Style de texte atténué (secondaire).
pub fn muted_text(_theme: &Theme) -> iced::widget::text::Style {
    iced::widget::text::Style { color: Some(MUTED) }
}

/// Style de texte coloré.
pub fn colored_text(color: Color) -> impl Fn(&Theme) -> iced::widget::text::Style {
    move |_theme| iced::widget::text::Style { color: Some(color) }
}

/// Fond général dégradé.
pub fn app_background(_theme: &Theme) -> container::Style {
    let linear = iced::gradient::Linear::new(1.57_f32)
        .add_stop(0.0, color!(0x0D1426))
        .add_stop(1.0, BG);
    container::Style {
        background: Some(Background::Gradient(Gradient::Linear(linear))),
        text_color: Some(TEXT),
        ..Default::default()
    }
}

/// Surface simple (panneau, section).
pub fn surface(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        border: iced::Border {
            color: BORDER,
            width: 1.0,
            radius: Radius::LG.into(),
        },
        ..Default::default()
    }
}

/// Rayon de bordure d'une carte : arrondi sur les angles droits
/// (haut-droit et bas-droit) seulement ; les angles gauches restent
/// carrés, le côté gauche étant occupé par la barre d'accent.
fn card_radius_right() -> iced::border::Radius {
    iced::border::Radius {
        top_left: 0.0,
        top_right: Radius::CARD,
        bottom_right: Radius::CARD,
        bottom_left: 0.0,
    }
}

/// Carte : bordure + ombre douce. Arrondie uniquement sur la droite.
pub fn card(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        border: iced::Border {
            color: BORDER,
            width: 1.0,
            radius: card_radius_right(),
        },
        shadow: Shadow {
            color: color!(0x000000, 0.35),
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    }
}

/// Carte teintée par état (accent gauche + fond très légèrement teinté).
pub fn card_with_tone(tone: StatusTone) -> impl Fn(&Theme) -> container::Style {
    let base = tone_color(tone);
    move |_theme| container::Style {
        background: Some(Background::Color(match tone {
            StatusTone::Neutral => SURFACE,
            StatusTone::Active => color!(0x34D399, 0.04),
            StatusTone::Pending => color!(0xFBBF24, 0.05),
            StatusTone::Error => color!(0xF87171, 0.06),
        })),
        border: iced::Border {
            color: Color { a: 0.25, ..base },
            width: 1.0,
            radius: card_radius_right(),
        },
        shadow: Shadow {
            color: color!(0x000000, 0.35),
            offset: iced::Vector::new(0.0, 6.0),
            blur_radius: 18.0,
        },
        ..Default::default()
    }
}

/// Barre d'accent verticale gauche, arrondie comme la carte sur tous ses coins.
pub fn accent_bar(tone: StatusTone) -> impl Fn(&Theme) -> container::Style {
    let base = tone_color(tone);
    move |_theme| container::Style {
        background: Some(Background::Color(base)),
        border: iced::Border {
            radius: Radius::CARD.into(),
            ..Default::default()
        },
        ..Default::default()
    }
}

/// Carte modale.
pub fn modal_card(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SURFACE)),
        border: iced::Border {
            color: BORDER,
            width: 1.0,
            radius: Radius::MODAL.into(),
        },
        shadow: Shadow {
            color: color!(0x000000, 0.45),
            offset: iced::Vector::new(0.0, 12.0),
            blur_radius: 32.0,
        },
        ..Default::default()
    }
}

/// Pied de page.
pub fn footer(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SIDEBAR)),
        border: iced::Border {
            color: BORDER,
            width: 1.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

/// Pastille d'état.
pub fn pill(tone: StatusTone) -> impl Fn(&Theme) -> container::Style {
    let base = tone_color(tone);
    move |_theme| container::Style {
        background: Some(Background::Color(Color { a: 0.16, ..base })),
        border: iced::Border {
            color: Color { a: 0.45, ..base },
            width: 1.0,
            radius: Radius::PILL.into(),
        },
        text_color: Some(base),
        ..Default::default()
    }
}

/// Scrim de modale.
pub fn scrim(_theme: &Theme) -> container::Style {
    container::Style {
        background: Some(Background::Color(SCRIM)),
        ..Default::default()
    }
}

/// Colore une icône vectorielle.
pub fn icon_style(color: Color) -> impl Fn(&Theme, svg::Status) -> svg::Style {
    move |_theme, _status| svg::Style { color: Some(color) }
}

// --- Styles de bouton (réexportés par `components::button`) ------------------

/// Bouton principal (dégradé accent).
pub fn primary_button(_theme: &Theme, status: button::Status) -> button::Style {
    let (alpha, offset) = match status {
        button::Status::Hovered => (0.92, -1.0),
        button::Status::Pressed => (0.82, 0.0),
        button::Status::Disabled => (0.35, 0.0),
        button::Status::Active => (1.0, 0.0),
    };
    button::Style {
        background: Some(accent_background().scale_alpha(alpha)),
        text_color: ON_ACCENT,
        border: iced::Border {
            color: Color { a: 0.0, ..ACCENT },
            width: 0.0,
            radius: Radius::MD.into(),
        },
        shadow: Shadow {
            color: color!(0x7C6CF6, 0.28),
            offset: iced::Vector::new(0.0, offset),
            blur_radius: 14.0,
        },
        ..Default::default()
    }
}

/// Bouton secondaire discret.
pub fn ghost_button(_theme: &Theme, status: button::Status) -> button::Style {
    let background = match status {
        button::Status::Hovered => Background::Color(SURFACE_HOVER),
        button::Status::Pressed => Background::Color(BORDER),
        button::Status::Disabled => Background::Color(Color { a: 0.4, ..SURFACE }),
        button::Status::Active => Background::Color(Color { a: 0.6, ..SURFACE }),
    };
    button::Style {
        background: Some(background),
        text_color: if matches!(status, button::Status::Disabled) {
            MUTED
        } else {
            TEXT
        },
        border: iced::Border {
            color: BORDER,
            width: 1.0,
            radius: Radius::MD.into(),
        },
        ..Default::default()
    }
}

/// Bouton dangereux.
pub fn danger_button(_theme: &Theme, status: button::Status) -> button::Style {
    let base = match status {
        button::Status::Hovered => color!(0xF87171, 0.24),
        button::Status::Pressed => color!(0xF87171, 0.34),
        button::Status::Disabled => color!(0xF87171, 0.08),
        button::Status::Active => color!(0xF87171, 0.14),
    };
    button::Style {
        background: Some(Background::Color(base)),
        text_color: DANGER,
        border: iced::Border {
            color: color!(0xF87171, 0.4),
            width: 1.0,
            radius: Radius::MD.into(),
        },
        ..Default::default()
    }
}

/// Bouton totalement invisible : zone de capture de clic sans aucun rendu.
/// Utile pour détecter un clic sur le fond vide sans bloquer les enfants.
pub fn button_invisible(_theme: &Theme, _status: button::Status) -> button::Style {
    button::Style {
        background: None,
        border: iced::Border {
            color: iced::Color::TRANSPARENT,
            width: 0.0,
            radius: 0.0.into(),
        },
        ..Default::default()
    }
}

/// Bouton d'entrée texte.
pub fn input_style(_theme: &Theme, status: text_input::Status) -> text_input::Style {
    let focused = matches!(status, text_input::Status::Focused { .. });
    text_input::Style {
        background: Background::Color(SIDEBAR),
        border: iced::Border {
            color: if focused { ACCENT } else { BORDER },
            width: if focused { 2.0 } else { 1.0 },
            radius: Radius::MD.into(),
        },
        icon: MUTED,
        placeholder: PLACEHOLDER,
        value: TEXT,
        selection: color!(0x7C6CF6, 0.4),
    }
}

/// Règle horizontale.
pub fn rule(_theme: &Theme) -> iced::widget::rule::Style {
    iced::widget::rule::Style {
        color: BORDER,
        radius: 0.0.into(),
        fill_mode: iced::widget::rule::FillMode::Full,
        snap: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_tone_colors_are_distinct() {
        assert_eq!(tone_color(StatusTone::Neutral), NEUTRAL);
        assert_eq!(tone_color(StatusTone::Active), SUCCESS);
        assert_eq!(tone_color(StatusTone::Pending), WARNING);
        assert_eq!(tone_color(StatusTone::Error), DANGER);
    }

    #[test]
    fn test_theme_uses_our_palette() {
        let theme = theme();
        assert_eq!(theme.palette().background, BG);
        assert_eq!(theme.palette().primary, ACCENT);
        assert_eq!(theme.palette().warning, WARNING);
    }

    #[test]
    fn test_accent_is_a_gradient() {
        assert!(matches!(accent_background(), Background::Gradient(_)));
    }
}
