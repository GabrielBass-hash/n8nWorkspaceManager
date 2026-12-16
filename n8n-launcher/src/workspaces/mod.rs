//! Workspaces module: CRUD and lifecycle orchestration.
//! Port de `src/n8n_launcher/workspaces/`.

pub mod ci;
pub mod close;
pub mod dialogs;
pub mod errors;
pub mod integration_harness;
#[cfg(test)]
pub mod integration_tests;
pub mod manager;
pub mod status;
pub mod status_data;
