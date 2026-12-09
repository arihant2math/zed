//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/regions/ReScope.kt

use crate::types::regions::scope::Scope;

/// A concrete region naming some statically determined scope (e.g. an expression or sequence of
/// statements) within the current function.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ReScope {
    pub scope: Scope,
}

impl ReScope {
    pub fn new(scope: Scope) -> ReScope {
        ReScope { scope }
    }
}
