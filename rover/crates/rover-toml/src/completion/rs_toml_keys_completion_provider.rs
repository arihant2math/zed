//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/RsTomlKeysCompletionProvider.kt

use std::sync::OnceLock;

use rover_db::RoverDb;
use rover_ide::framework::completion::{CompletionParameters, CompletionProvider, CompletionResultSet};
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::toml_syntax::{AnyTomlHeaderOwner, AnyTomlKeyValueOwner, TomlKeySegment};

use crate::completion::toml_schema::TomlSchema;

/// Completes the table names and keys of `Cargo.toml` from [`EXAMPLE_CARGO_TOML`].
#[derive(Debug, Default)]
pub struct CargoTomlKeysCompletionProvider {
    cached_schema: OnceLock<TomlSchema>,
}

impl CargoTomlKeysCompletionProvider {
    pub fn new() -> CargoTomlKeysCompletionProvider {
        CargoTomlKeysCompletionProvider::default()
    }
}

impl CompletionProvider for CargoTomlKeysCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }
}

/// The table containing `key` if it is a top-level table of the file.
fn top_level_table(key: &TomlKeySegment) -> Option<AnyTomlKeyValueOwner> {
    todo!()
}

/// The first segment of the header key of `table`.
fn name(table: &AnyTomlHeaderOwner) -> Option<String> {
    todo!()
}

// Example from https://doc.crates.io/manifest.html,
// basic completion is automatically generated from it.
const EXAMPLE_CARGO_TOML: &str = r#"

[package]
name = "hello_world" # the name of the package
version = "0.1.0"    # the current version, obeying semver
authors = ["you@example.com"]
build = "build.rs"
documentation = "https://docs.rs/example"
exclude = ["build/**/*.o", "doc/**/*.html"]
include = ["src/**/*", "Cargo.toml"]
publish = false
workspace = "path/to/workspace/root"
edition = "2018"
rust-version = "1.56"  # supported in the coming 1.56 release

links = "..."
default-run = "..."
autobins = false
autoexamples = false
autotests = false
autobenches = false
resolver = "..."

description = "..."
homepage = "..."
repository = "..."
readme = "..."
keywords = ["...", "..."]
categories = ["...", "..."]
license = "..."
license-file = "..."

[badges]
appveyor = { repository = "...", branch = "master", service = "github" }
circle-ci = { repository = "...", branch = "master" }
gitlab = { repository = "...", branch = "master" }
travis-ci = { repository = "...", branch = "master" }
codecov = { repository = "...", branch = "master", service = "github" }
coveralls = { repository = "...", branch = "master", service = "github" }
is-it-maintained-issue-resolution = { repository = "..." }
is-it-maintained-open-issues = { repository = "..." }
maintenance = { status = "..." }

[profile.release]
opt-level = 3
debug = false
split-debuginfo = "..."
strip = "none"
rpath = false
lto = false
debug-assertions = false
codegen-units = 1
panic = 'unwind'
incremental = true
overflow-checks = true

[features]
default = ["jquery", "uglifier", "session"]

[workspace]
members = ["path/to/member1", "path/to/member2", "path/to/member3/*"]
exclude = ["path1", "path/to/dir2"]
default-members = ["path/to/member2", "path/to/member3/foo"]

[dependencies]
foo = { git = 'https://github.com/example/foo' }

[dev-dependencies]
tempdir = "0.3"

[build-dependencies]
gcc = "0.3"

[lib]
name = "foo"
path = "src/lib.rs"
crate-type = ["dylib", "staticlib", "cdylib", "rlib"]
test = true
doctest = true
bench = true
doc = true
plugin = false
proc-macro = false
harness = true
edition = "2018"

[[example]]
name = "foo"
path = "src/lib.rs"
test = true
doctest = true
bench = true
doc = true
plugin = false
harness = true
required-features = ["postgres", "tools"]
edition = "2018"

[[bin]]
name = "foo"
path = "src/lib.rs"
test = true
doctest = true
bench = true
doc = true
plugin = false
harness = true
required-features = ["postgres", "tools"]
edition = "2018"

[[test]]
name = "foo"
path = "src/lib.rs"
test = true
doctest = true
bench = true
doc = true
plugin = false
harness = true
required-features = ["postgres", "tools"]
edition = "2018"

[[bench]]
name = "foo"
path = "src/lib.rs"
test = true
doctest = true
bench = true
doc = true
plugin = false
harness = true
required-features = ["postgres", "tools"]
edition = "2018"

[patch.crates-io]
foo = { git = 'https://github.com/example/foo' }
"#;
