//! The intellij-rust test harness: `RsTestBase` fixtures with inline markers and multi-file
//! trees, project descriptors with a prebuilt standard library, golden fixture serializers, the
//! data-driven runner of the extracted test corpus and typed test bases, all reaching the
//! semantic engine through [`hooks::TestEngineHooks`].

pub mod corpus;
pub mod descriptors;
pub mod editor_highlighter;
pub mod file_tree;
pub mod fixture;
pub mod golden;
pub mod harness;
pub mod hooks;
pub mod json_runner;
pub mod kotlin_dsl;
pub mod markers;
pub mod mock_server;
pub mod rainbow;
pub mod real_project;
pub mod runconfig;
pub mod stdlib_cache;
pub mod suggested_refactoring;
pub mod test_wrapping;
pub mod toolchain;
pub mod undo;
pub mod usage_view;
pub mod util;
pub mod xml;

pub use regex;
