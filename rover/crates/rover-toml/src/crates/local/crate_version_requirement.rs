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
        let requirements: Vec<&str> = text.split(',').map(str::trim).collect();
        if requirements.len() > 1
            && requirements
                .iter()
                .any(|requirement| requirement.is_empty())
        {
            return None;
        }

        let parsed: Vec<VersionReq> = requirements
            .iter()
            .filter_map(|requirement| parse_version_req(&normalize_version(requirement)))
            .collect();
        if parsed.len() != requirements.len() {
            return None;
        }

        Some(CrateVersionRequirement::new(parsed))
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
    if version.trim().is_empty() {
        return version.to_owned();
    }

    // Exact and range-based requirements need to be padded from the right by zeros so that the
    // unspecified parts are not treated as wildcards: `=1.2` would otherwise mean `=1.2.*`.
    let mut normalized = version.to_owned();
    if normalized.starts_with(['<', '>', '=']) {
        while normalized.matches('.').count() < 2 {
            normalized.push_str(".0");
        }
    }

    // Cargo treats requirements like `1.2.3` as if they had a caret at the beginning, while
    // a bare version is an exact one for some semver libraries.
    if normalized.starts_with(|c: char| c.is_ascii_digit()) && !normalized.contains('*') {
        format!("^{normalized}")
    } else {
        normalized
    }
}

fn parse_version_req(text: &str) -> Option<VersionReq> {
    if text.trim().is_empty() {
        return Some(VersionReq::STAR);
    }
    VersionReq::parse(text).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(requirement: &str, version: &str) -> Option<bool> {
        let requirement = CrateVersionRequirement::build(requirement)?;
        Some(requirement.matches(&Version::parse(version).unwrap()))
    }

    #[test]
    fn normalizes() {
        assert_eq!(normalize_version("=1"), "=1.0.0");
        assert_eq!(normalize_version(">2.3"), ">2.3.0");
        assert_eq!(normalize_version("1.2.3"), "^1.2.3");
        assert_eq!(normalize_version("1.*"), "1.*");
        assert_eq!(normalize_version(""), "");
    }

    #[test]
    fn builds_and_matches() {
        assert_eq!(matches("1.2", "1.3.0"), Some(true));
        assert_eq!(matches("1.2", "2.0.0"), Some(false));
        assert_eq!(matches(">=1.2, <1.5", "1.4.0"), Some(true));
        assert_eq!(matches(">=1.2, <1.5", "1.5.0"), Some(false));
        assert_eq!(matches(">=1.2,", "1.5.0"), None);
        assert_eq!(matches("foo", "1.5.0"), None);
        assert_eq!(matches("*", "1.5.0"), Some(true));
        assert_eq!(matches("", "1.5.0"), Some(true));
    }

    #[test]
    fn detects_pinned() {
        assert!(CrateVersionRequirement::build("=1.2").unwrap().is_pinned());
        assert!(!CrateVersionRequirement::build("1.2").unwrap().is_pinned());
    }
}
