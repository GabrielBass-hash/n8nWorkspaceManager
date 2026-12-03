//! Jetons de design : valeurs **pures**, sans rendu.
//!
//! Aucune vue n'écrit de couleur, taille, espacement ou rayon en dur : elle
//! consomme ces tokens. Cela garantit cohérence et thème sombre/clair unique.

/// Échelle d'espacements (en pixels logiques). `Spacing::MD`, etc.
pub struct Spacing;

impl Spacing {
    /// 4 — micro-espacements internes.
    pub const XS: f32 = 4.0;
    /// 8 — petit gap.
    pub const SM: f32 = 8.0;
    /// 12 — gap par défaut.
    pub const MD: f32 = 12.0;
    /// 16 — respiration entre blocs.
    pub const LG: f32 = 16.0;
    /// 24 — sectionnement.
    pub const XL: f32 = 24.0;
    /// 32 — marges de page / respiration large.
    pub const XXL: f32 = 32.0;
    /// Marge horizontale de la zone de contenu.
    pub const PAGE_X: f32 = 28.0;
    /// Marge verticale de la zone de contenu.
    pub const PAGE_Y: f32 = 16.0;
}

/// Rayons de bordure. `Radius::CARD`, etc.
pub struct Radius;

impl Radius {
    /// Petit (badges, chips).
    pub const SM: f32 = 7.0;
    /// Boutons/entrées.
    pub const MD: f32 = 9.0;
    /// Grand (panneaux).
    pub const LG: f32 = 12.0;
    /// Cartes.
    pub const CARD: f32 = 16.0;
    /// Cartes modales.
    pub const MODAL: f32 = 16.0;
    /// Pastilles pleines.
    pub const PILL: f32 = 999.0;
}

/// Échelle typographique (taille en pixels). `FontSize::MD`, etc.
pub struct FontSize;

impl FontSize {
    /// 11 — méta, horodatages.
    pub const XS: f32 = 11.0;
    /// 12 — légendes, badges.
    pub const SM: f32 = 12.0;
    /// 13 — corps secondaire.
    pub const MD: f32 = 13.0;
    /// 14 — corps principal.
    pub const BASE: f32 = 14.0;
    /// 17 — titres de carte.
    pub const LG: f32 = 17.0;
    /// 19 — titres de modale.
    pub const XL: f32 = 19.0;
    /// 22 — titres de section.
    pub const TITLE: f32 = 22.0;
    /// 27 — titre de page.
    pub const DISPLAY: f32 = 27.0;
}

/// Dimensions d'une carte workspace (portrait : moins large, plus long).
pub struct Card;

impl Card {
    /// Largeur fixe de chaque carte (format portrait).
    pub const WIDTH: f32 = 280.0;
    /// Hauteur fixe : identique face avant et face arrière pour éviter tout
    /// saut de taille au flip Git.
    pub const HEIGHT: f32 = 400.0;
}

/// Breakpoints responsive de la grille de cartes.
pub struct Breakpoint;

impl Breakpoint {
    /// Sous ce seuil, une colonne.
    pub const SINGLE_COLUMN: f32 = 760.0;
    /// Au-dessus, trois colonnes.
    pub const TRIPLE_COLUMN: f32 = 1180.0;
}

/// Largeur des modales.
pub struct Modal;

impl Modal {
    /// Modale « nouveau workspace ».
    pub const CREATE_WIDTH: f32 = 480.0;
    /// Modale « suppression ».
    pub const CONFIRM_WIDTH: f32 = 460.0;
}
