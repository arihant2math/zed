//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsReferenceElement.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::RsElement;
use crate::resolve::ref_::RsReference;

/// The basic methods for reference implementations (`RsReferenceBase`). Not to be used in
/// analysis.
pub trait RsReferenceElementBase: RsElement {
    /// The token holding the name the element refers to by.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken>;

    /// The unescaped text of the reference name element.
    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr>;
}

/// An element that optionally has a reference.
pub trait RsReferenceElement: RsReferenceElementBase {
    type Reference: RsReference + ?Sized;

    fn reference(&self, db: &RoverDb) -> Option<Box<Self::Reference>>;
}

/// An element that always has a reference: its reference and reference name element are never
/// `None`.
pub trait RsMandatoryReferenceElement: RsReferenceElement {}
