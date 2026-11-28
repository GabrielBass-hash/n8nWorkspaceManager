//! Interface `iced` du lanceur : thème, icônes, composants, écrans.
//!
//! La logique métier reste dans `app` et `workspaces` ; ce module ne contient
//! que de la présentation. Chaque écran est un sous-module TEA autonome
//! (`State` + `Message` + `update` + `view`), l'application ne fait
//! qu'orchestrer et router.

pub mod components;
pub mod icons;
pub mod ids;
pub mod screens;
pub mod shell;
pub mod theme;

pub use theme::{tokens, tokens::*};
