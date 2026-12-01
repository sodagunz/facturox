//! UI-neutral local application and pure Inventory model.
pub mod backend;
mod database;
pub mod domain;
pub mod error;
#[cfg(debug_assertions)]
pub mod fake_arca;
pub mod fiscal;
mod stored;
