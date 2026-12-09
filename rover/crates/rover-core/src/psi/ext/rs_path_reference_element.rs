//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPathReferenceElement.kt

use crate::psi::ext::RsReferenceElement;
use crate::resolve::ref_::RsPathReference;

/// An element whose reference is a path reference, i.e. a path.
pub trait RsPathReferenceElement: RsReferenceElement<Reference = dyn RsPathReference> {}
