//! n8n-launcher — cross-platform launcher for isolated n8n workspaces.
//! Rust rewrite. CLI/ GUI entry point.

#![allow(clippy::all)]
#![allow(unused_must_use)]

pub mod app;
pub mod core;
pub mod database;
pub mod docker;
pub mod git;
pub mod github;
pub mod monitoring;
pub mod n8n;
pub mod platform;
pub mod remote;
pub mod test_support;
pub mod ui;
pub mod workspaces;

#[cfg(test)]
/// Verrou commun sérialisant les tests qui modifient la variable d'env `PATH`
/// (ex. binaires `gh`, `git`, `ssh`, `scp` mockés). Sans cela, les tests
/// Rust tournant en parallèle se marchent dessus sur `PATH`, ce qui cause
/// des échecs en cascade (`PoisonError` sur les mutex `ENV_LOCK`).
pub(crate) static TEST_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub use core::models::*;
