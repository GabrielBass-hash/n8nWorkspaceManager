//! Composant atomique : carte.

use iced::widget::{Container, container};
use iced::{Element, Length, Theme};

use crate::ui::theme::Spacing;

/// Carte style « surface » avec bordure + ombre.
pub fn card<'a, Message>(
    content: impl Into<Element<'a, Message>>,
) -> Container<'a, Message, Theme> {
    container(content.into())
        .padding(Spacing::LG)
        .width(Length::Fill)
        .style(crate::ui::theme::card)
}

/// Carte modale de largeur définie.
pub fn card_fixed<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    width: f32,
) -> Container<'a, Message, Theme> {
    container(content.into())
        .padding(Spacing::XL)
        .width(Length::Fixed(width))
        .style(crate::ui::theme::modal_card)
}

/// Carte avec hauteur fixe : empêche le layout shift quand le contenu
/// change (face avant / face arrière). La hauteur doit être identique
/// pour toutes les cartes d'une même grille.
///
/// Le contenu garde son alignement naturel (à gauche) ; le centrage
/// vertical se fait par les espaces de remplissage dans la colonne
/// contenue.
pub fn card_fixed_height<'a, Message>(
    content: impl Into<Element<'a, Message>>,
    height: f32,
) -> Container<'a, Message, Theme> {
    container(content.into())
        .padding(Spacing::LG)
        .width(Length::Fill)
        .height(Length::Fixed(height))
        .style(crate::ui::theme::card)
}

/// Panneau simple.
pub fn panel<'a, Message>(
    content: impl Into<Element<'a, Message>>,
) -> Container<'a, Message, Theme> {
    container(content.into())
        .padding(Spacing::LG)
        .width(Length::Fill)
        .style(crate::ui::theme::surface)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::widget::text;

    #[test]
    fn test_card_smoke() {
        let _: Container<'static, (), Theme> = card(text("x"));
        let _: Container<'static, (), Theme> = card_fixed(text("x"), 320.0);
        let _: Container<'static, (), Theme> = panel(text("x"));
    }

    #[test]
    fn test_card_fixed_height_smoke() {
        let _: Container<'static, (), Theme> = card_fixed_height(text("x"), 260.0);
    }
}
