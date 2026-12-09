//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/RsPathResolveResult.kt

use crate::psi::element::AnyRsElement;
use crate::resolve::scope_entry::Namespaces;
use crate::types::substitution::Substitution;

/// A resolve result of [`RsPathReferenceImpl`](crate::resolve::ref_::RsPathReferenceImpl).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsPathResolveResult<T = AnyRsElement> {
    pub element: T,
    pub resolved_subst: Substitution,
    pub is_visible: bool,
    pub namespaces: Namespaces,
}

impl<T> RsPathResolveResult<T> {
    pub fn new(
        element: T,
        resolved_subst: Substitution,
        is_visible: bool,
        namespaces: Namespaces,
    ) -> RsPathResolveResult<T> {
        RsPathResolveResult {
            element,
            resolved_subst,
            is_visible,
            namespaces,
        }
    }

    pub fn is_valid_result(&self) -> bool {
        true
    }
}
