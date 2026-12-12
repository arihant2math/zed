//! The Rover language server: LSP 3.17, the Rust extensions Zed supports, and the custom
//! `rover/*` protocol, served over Content-Length framed JSON-RPC.

pub mod config;
pub mod convert;
pub mod engine;
pub mod handlers;
pub mod protocol;
mod published;
pub mod sandbox;
pub mod server;
pub mod state;
pub mod transport;

#[cfg(test)]
mod tests;

pub use crate::engine::RoverEngine;
pub use crate::handlers::{EngineHooks, NoEngine};
pub use crate::server::{Notifier, ServerOptions, run};
pub use crate::transport::Connection;
