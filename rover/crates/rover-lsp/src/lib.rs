//! The Rover language server: LSP 3.17, the Rust extensions Zed supports, and the custom
//! `rover/*` protocol, served over Content-Length framed JSON-RPC.

pub mod convert;
pub mod handlers;
pub mod protocol;
pub mod server;
pub mod transport;

#[cfg(test)]
mod tests;

pub use crate::handlers::{EngineHooks, NoEngine};
pub use crate::server::{ServerOptions, run};
pub use crate::transport::Connection;
