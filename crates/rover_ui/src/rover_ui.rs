//! GPUI surfaces for the Rover Rust language server.

pub mod actions;
pub mod banners;
pub mod cargo_panel;
pub mod client;
pub mod editor_actions;
pub mod linter_status;
pub mod macro_expansion;
pub mod new_crate_modal;
pub mod new_project_modal;
pub mod protocol;
pub mod refactoring;
pub mod repl_panel;
pub mod ssr_modal;

pub use client::RoverClient;

use gpui::App;

pub fn init(_cx: &mut App) {}
