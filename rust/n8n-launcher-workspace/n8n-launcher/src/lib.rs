//! n8n-launcher — cross-platform launcher for isolated n8n workspaces.
//! Rust rewrite. CLI/ GUI entry point.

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
pub mod ui;
pub mod workspaces;

pub use core::models::*;
