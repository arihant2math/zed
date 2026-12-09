//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/CargoConstants.kt

pub struct CargoConstants;

impl CargoConstants {
    pub const MANIFEST_FILE: &str = "Cargo.toml";
    pub const XARGO_MANIFEST_FILE: &str = "Xargo.toml";
    pub const LOCK_FILE: &str = "Cargo.lock";

    // Cargo also reads config files without the `.toml` extension, such as `.cargo/config`.
    // If both files exist, Cargo uses the file without the extension.
    pub const CONFIG_FILE: &str = "config";
    pub const CONFIG_TOML_FILE: &str = "config.toml";

    // https://rust-lang.github.io/rustup/overrides.html#the-toolchain-file
    pub const TOOLCHAIN_FILE: &str = "rust-toolchain";
    pub const TOOLCHAIN_TOML_FILE: &str = "rust-toolchain.toml";

    pub const BUILD_FILE: &str = "build.rs";

    pub const RUST_BACKTRACE_ENV_VAR: &str = "RUST_BACKTRACE";
}

pub struct ProjectLayout;

impl ProjectLayout {
    pub const SOURCES: &[&str] = &["src", "examples"];
    pub const TESTS: &[&str] = &["tests", "benches"];
    pub const TARGET: &str = "target";
}
