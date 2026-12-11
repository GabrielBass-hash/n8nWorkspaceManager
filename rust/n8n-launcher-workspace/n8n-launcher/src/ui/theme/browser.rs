//! Browser theme CSS generator.
//!
//! Produces a complete CSS string that remaps n8n's design-system CSS variables
//! to the launcher's palette, ensuring visual coherence between the iced UI
//! and the Chromium-hosted n8n editor.

use crate::ui::theme::{self, Color};

/// Hex representation used in the CSS template (e.g. "#0B1020").
/// Uses the sRGB components directly (the palette constants are defined in sRGB).
fn hex(c: Color) -> String {
    let r = (c.r * 255.0).round() as u8;
    let g = (c.g * 255.0).round() as u8;
    let b = (c.b * 255.0).round() as u8;
    let a = (c.a * 255.0).round() as u8;
    if a >= 255 {
        format!("#{r:02X}{g:02X}{b:02X}")
    } else {
        format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

/// Alpha blend helper: returns `color` with alpha multiplied by `alpha_mult` (0..inf),
/// clamped to 1.0, as a hex string with alpha.
fn alpha(c: Color, alpha_mult: f32) -> String {
    let r = (c.r * 255.0).round() as u8;
    let g = (c.g * 255.0).round() as u8;
    let b = (c.b * 255.0).round() as u8;
    let a = (c.a * alpha_mult).min(1.0);
    let a = (a * 255.0).round() as u8;
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

/// Alpha blend helper for opaque colors: returns `color` with alpha = `alpha_val` (0..1),
/// as a hex string with alpha.
fn alpha_val(c: Color, alpha_val: f32) -> String {
    let r = (c.r * 255.0).round() as u8;
    let g = (c.g * 255.0).round() as u8;
    let b = (c.b * 255.0).round() as u8;
    let a = (alpha_val.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{r:02X}{g:02X}{b:02X}{a:02X}")
}

/// Returns the fully-resolved CSS string injected via CDP into every n8n page.
pub fn editor_css() -> String {
    // --- Launcher palette (single source of truth) ---
    let bg = hex(theme::BG);                 // #0B1020
    let sidebar = hex(theme::SIDEBAR);       // #0E1424
    let surface = hex(theme::SURFACE);       // #141B2E
    let surface_hover = hex(theme::SURFACE_HOVER); // #1B2440
    let border = hex(theme::BORDER);         // #24304D
    let text = hex(theme::TEXT);             // #E8ECF8
    let muted = hex(theme::MUTED);           // #93A0BD
    let accent = hex(theme::ACCENT);         // #7C6CF6
    let accent2 = hex(theme::ACCENT_2);      // #A855F7
    let success = hex(theme::SUCCESS);       // #34D399
    let warning = hex(theme::WARNING);       // #FBBF24
    let danger = hex(theme::DANGER);         // #F87171

    // --- Derived / intermediate tokens ---
    let muted_dark = alpha(theme::MUTED, 0.6);        // for --color--neutral-600
    let muted_light = alpha(theme::MUTED, 1.3);       // lighter, clamped in alpha()
    let text_muted = alpha_val(theme::TEXT, 0.7);
    let text_subtle = alpha_val(theme::TEXT, 0.5);
    let text_bright = alpha_val(theme::TEXT, 0.9);

    let accent_hover = alpha(theme::ACCENT, 0.85);
    let accent_active = alpha(theme::ACCENT, 0.7);

    let success_dim = alpha(theme::SUCCESS, 0.7);
    let warning_dim = alpha(theme::WARNING, 0.7);
    let danger_bright = alpha(theme::DANGER, 1.2);    // clamped in alpha()
    let danger_dim = alpha(theme::DANGER, 0.7);

    let border_alpha_10 = alpha_val(theme::BORDER, 0.1);
    let border_alpha_15 = alpha_val(theme::BORDER, 0.15);
    let border_alpha_20 = alpha_val(theme::BORDER, 0.2);
    let border_alpha_30 = alpha_val(theme::BORDER, 0.3);
    let border_alpha_40 = alpha_val(theme::BORDER, 0.4);
    let border_alpha_70 = alpha_val(theme::BORDER, 0.7);

    let bg_alpha_78 = alpha_val(theme::BG, 0.78);

    let accent_alpha_25 = alpha_val(theme::ACCENT, 0.25);
    let accent_alpha_30 = alpha_val(theme::ACCENT, 0.3);

    let warning_dim_alpha = alpha_val(theme::WARNING, 0.15);

    // --- Load and populate template ---
    let template = include_str!("../../../assets/browser/n8n-theme.css");

    template
        .replace("__BG__", &bg)
        .replace("__SIDEBAR__", &sidebar)
        .replace("__SURFACE__", &surface)
        .replace("__SURFACE_HOVER__", &surface_hover)
        .replace("__BORDER__", &border)
        .replace("__MUTED__", &muted)
        .replace("__MUTED_DARK__", &muted_dark)
        .replace("__MUTED_LIGHT__", &muted_light)
        .replace("__TEXT__", &text)
        .replace("__TEXT_SUBTLE__", &text_subtle)
        .replace("__TEXT_MUTED__", &text_muted)
        .replace("__TEXT_BRIGHT__", &text_bright)
        .replace("__ACCENT__", &accent)
        .replace("__ACCENT_2__", &accent2)
        .replace("__ACCENT_HOVER__", &accent_hover)
        .replace("__ACCENT_ACTIVE__", &accent_active)
        .replace("__SUCCESS__", &success)
        .replace("__SUCCESS_DIM__", &success_dim)
        .replace("__WARNING__", &warning)
        .replace("__WARNING_DIM__", &warning_dim)
        .replace("__WARNING_DIM_ALPHA__", &warning_dim_alpha)
        .replace("__DANGER__", &danger)
        .replace("__DANGER_BRIGHT__", &danger_bright)
        .replace("__DANGER_DIM__", &danger_dim)
        .replace("__BORDER_ALPHA_10__", &border_alpha_10)
        .replace("__BORDER_ALPHA_15__", &border_alpha_15)
        .replace("__BORDER_ALPHA_20__", &border_alpha_20)
        .replace("__BORDER_ALPHA_30__", &border_alpha_30)
        .replace("__BORDER_ALPHA_40__", &border_alpha_40)
        .replace("__BORDER_ALPHA_70__", &border_alpha_70)
        .replace("__BG_ALPHA_78__", &bg_alpha_78)
        .replace("__ACCENT_ALPHA_25__", &accent_alpha_25)
        .replace("__ACCENT_ALPHA_30__", &accent_alpha_30)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn css_contains_no_placeholders() {
        let css = editor_css();
        assert!(
            !css.contains("__"),
            "unresolved placeholder: {}",
            css.lines().find(|l| l.contains("__")).unwrap_or("")
        );
    }

    #[test]
    fn css_contains_launcher_colors() {
        let css = editor_css();
        assert!(css.contains("#0B1020"), "BG missing");
        assert!(css.contains("#7C6CF6"), "ACCENT missing");
        assert!(css.contains("#A855F7"), "ACCENT_2 missing");
        assert!(css.contains("#34D399"), "SUCCESS missing");
        assert!(css.contains("#FBBF24"), "WARNING missing");
        assert!(css.contains("#F87171"), "DANGER missing");
    }

    #[test]
    fn css_has_important_and_body_selectors() {
        let css = editor_css();
        assert!(css.contains("!important"), "no !important");
        assert!(css.contains("body[data-theme"), "body[data-theme selector missing");
        assert!(css.contains("color-scheme: dark"), "color-scheme missing");
    }

    #[test]
    fn hex_format_is_valid() {
        assert_eq!(hex(theme::BG), "#0B1020");
        assert_eq!(hex(theme::ACCENT), "#7C6CF6");
        assert_eq!(hex(theme::TEXT), "#E8ECF8");
    }

    #[test]
    fn alpha_clamping_works() {
        // alpha multiplier > 1 should clamp to 1.0
        let bright = alpha(theme::ACCENT, 2.0);
        assert!(bright.ends_with("FF")); // alpha = 255 = FF
        // alpha multiplier < 1 should reduce
        let dim = alpha(theme::ACCENT, 0.5);
        assert!(!dim.ends_with("FF"));
    }
}