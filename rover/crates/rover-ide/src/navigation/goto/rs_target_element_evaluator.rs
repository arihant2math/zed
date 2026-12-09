//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/navigation/goto/RsTargetElementEvaluator.kt

use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use rover_core::psi::element::AnyRsElement;
use rover_core::resolve::ref_::rs_reference::RsReference;

/// Customizes how the elements a navigation action works on are determined from references and
/// name identifiers, IntelliJ's `TargetElementEvaluatorEx2`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTargetElementEvaluator;

impl RsTargetElementEvaluator {
    /// A flag of [`RsTargetElementEvaluator::get_element_by_reference`]: the element a name
    /// identifier belongs to is an acceptable target.
    pub const ELEMENT_NAME_ACCEPTED: u32 = 0x02;

    /// Allows to intercept the resolution of `reference`.
    ///
    /// `None` means "use the default logic", i.e. resolve the reference.
    pub fn get_element_by_reference(
        &self,
        db: &RoverDb,
        reference: &dyn RsReference,
        flags: u32,
    ) -> Option<AnyRsElement> {
        todo!()
    }

    /// Resolves the reference to the `#[derive(...)]` meta item that derives the trait the
    /// reference resolves a member of.
    fn try_resolve_to_derive_meta_item(
        &self,
        db: &RoverDb,
        reference: &dyn RsReference,
    ) -> Option<AnyRsElement> {
        todo!()
    }

    /// The named element `element` is the name identifier of, also when the element is
    /// expanded from a macro call.
    ///
    /// `None` means "use the default logic".
    pub fn get_named_element(&self, db: &RoverDb, element: &SyntaxToken) -> Option<AnyRsElement> {
        todo!()
    }
}
