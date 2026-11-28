//! Composants atomiques réutilisables.
//!
//! Tous consomment les tokens du [`theme`](crate::ui::theme) ; aucune vue
//! n'écrit de couleur/espacement/rayon en dur. Les composants sont génériques
//! sur `Message` et n'appellent ni métier, ni réseau, ni disque.

pub mod badge;
pub mod button;
pub mod card;
pub mod collapsible_section;
pub mod empty_state;
pub mod icon;
pub mod input;
pub mod labeled;
pub mod modal;
pub mod pill;
pub mod section;
pub mod section_header;
pub mod stat_tile;
pub mod toast;

pub use badge::badge;
pub use button::*;
pub use card::*;
pub use collapsible_section::collapsible_section;
pub use empty_state::empty_state;
pub use icon::icon;
pub use input::input;
pub use labeled::labeled;
pub use modal::modal;
pub use pill::pill;
pub use section::section;
pub use section_header::section_header;
pub use stat_tile::stat_tile;
pub use toast::{toast, toast_style, ToastKind};
