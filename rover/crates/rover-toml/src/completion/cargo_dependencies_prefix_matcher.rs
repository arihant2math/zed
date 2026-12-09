//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/CargoDependenciesPrefixMatcher.kt

use rover_ide::framework::prefix_matcher::{MatchingMode, MinusculeMatcher};

/// Matches crate names ignoring the difference between `-` and `_`.
#[derive(Debug, Clone)]
pub struct CargoDependenciesPrefixMatcher {
    prefix: String,
    normalized_prefix: String,
    minuscule_matcher: MinusculeMatcher,
}

impl CargoDependenciesPrefixMatcher {
    pub fn new(prefix: impl Into<String>) -> CargoDependenciesPrefixMatcher {
        let prefix = prefix.into();
        let normalized_prefix = normalize(&prefix);
        let minuscule_matcher = MinusculeMatcher::new(&normalized_prefix, MatchingMode::IgnoreCase, "_");
        CargoDependenciesPrefixMatcher {
            prefix,
            normalized_prefix,
            minuscule_matcher,
        }
    }

    pub fn prefix(&self) -> &str {
        &self.prefix
    }

    pub fn prefix_matches(&self, name: &str) -> bool {
        self.minuscule_matcher.matches(&normalize(name))
    }

    pub fn clone_with_prefix(&self, prefix: &str) -> CargoDependenciesPrefixMatcher {
        CargoDependenciesPrefixMatcher::new(prefix)
    }
}

fn normalize(string: &str) -> String {
    string.replace('-', "_")
}
