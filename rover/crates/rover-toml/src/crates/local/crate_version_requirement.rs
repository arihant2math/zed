//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/crates/local/CrateVersionRequirement.kt

use semver::{Version, VersionReq};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrateVersionRequirement {
    requirements: Vec<VersionReq>,
    is_pinned: bool,
}

impl CrateVersionRequirement {
    fn new(requirements: Vec<VersionReq>) -> CrateVersionRequirement {
        let is_pinned = requirements
            .iter()
            .any(|requirement| requirement.to_string().starts_with('='));
        CrateVersionRequirement {
            requirements,
            is_pinned,
        }
    }

    pub fn is_pinned(&self) -> bool {
        self.is_pinned
    }

    pub fn matches(&self, version: &Version) -> bool {
        self.requirements
            .iter()
            .all(|requirement| requirement.matches(version))
    }

    pub fn build(text: &str) -> Option<CrateVersionRequirement> {
        todo!()
    }
}

/// Normalizes crate version requirements so that they are compatible with the semver library.
///
/// 1. Exact (`=x.y.z`) and range-based (`>x.y.z`, `<x.y.z`) version requirements are padded by
///    zeros from the right side: `=1` turns into `=1.0.0`, `>2.3` turns into `>2.3.0`.
/// 2. A caret is prepended to "compatible" version requirements (`x.y.z`) that do not contain a
///    wildcard (`*`), matching the behaviour of Cargo: `1.2.3` turns into `^1.2.3`.
///
/// See [Cargo Reference](https://doc.rust-lang.org/cargo/reference/specifying-dependencies.html#specifying-dependencies-from-cratesio).
fn normalize_version(version: &str) -> String {
    todo!()
}
