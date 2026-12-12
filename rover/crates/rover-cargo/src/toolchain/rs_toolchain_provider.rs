//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/RsToolchainProvider.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/toolchain/RsLocalToolchainProvider.kt

use std::sync::Arc;

use camino::Utf8Path;

use super::{RsLocalToolchain, RsToolchainBase};

/// Creates toolchains of a specific kind from their home paths.
pub trait RsToolchainProvider: Send + Sync {
    fn get_toolchain(&self, home_path: &Utf8Path) -> Option<Arc<dyn RsToolchainBase>>;
}

#[derive(Debug, Default)]
pub(crate) struct RsLocalToolchainProvider;

impl RsToolchainProvider for RsLocalToolchainProvider {
    fn get_toolchain(&self, home_path: &Utf8Path) -> Option<Arc<dyn RsToolchainBase>> {
        Some(Arc::new(RsLocalToolchain::new(home_path)))
    }
}

/// All registered providers, in the order they are queried.
pub(crate) fn toolchain_providers() -> &'static [&'static dyn RsToolchainProvider] {
    &[&RsLocalToolchainProvider]
}

/// The toolchain located at `home_path`, created by the first provider supporting it.
pub fn get_toolchain(home_path: &Utf8Path) -> Option<Arc<dyn RsToolchainBase>> {
    toolchain_providers()
        .iter()
        .find_map(|provider| provider.get_toolchain(home_path))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_toolchain() {
        let toolchain = get_toolchain(Utf8Path::new("/usr/bin")).unwrap();
        assert_eq!(toolchain.location(), "/usr/bin");
        assert_eq!(
            &*toolchain,
            &RsLocalToolchain::new("/usr/bin") as &dyn RsToolchainBase
        );
        assert_ne!(
            &*toolchain,
            &RsLocalToolchain::new("/usr/local/bin") as &dyn RsToolchainBase
        );
    }
}
