//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsReferenceBase.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode, RsNode};
use crate::resolve::ref_::rs_reference::RsReference;

/// The state and behaviour shared by all [`RsReference`]s: a reference of an element `T`
/// (an `RsReferenceElementBase`) named by its `referenceNameElement`.
///
/// References compare and hash by their element.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsReferenceBase<T: AstNode> {
    pub element: PsiNode<T>,
}

impl<T: AstNode> RsReferenceBase<T> {
    pub fn new(element: PsiNode<T>) -> RsReferenceBase<T> {
        RsReferenceBase { element }
    }

    pub fn element(&self) -> &PsiNode<T> {
        &self.element
    }

    /// The child of the element the reference range covers: its `referenceNameElement`.
    pub fn reference_anchor(&self, db: &RoverDb) -> Option<SyntaxElement> {
        todo!()
    }

    /// The range of [`RsReferenceBase::reference_anchor`] in the element, or an empty range if
    /// there is no anchor.
    pub fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.calculate_default_range_in_element(db)
    }

    pub fn calculate_default_range_in_element(&self, db: &RoverDb) -> TextRange {
        todo!()
    }

    /// The default [`RsReference::is_reference_to`]: whether `reference` resolves to `element`.
    pub fn is_reference_to(
        &self,
        db: &RoverDb,
        reference: &(impl RsReference + ?Sized),
        element: &AnyRsElement,
    ) -> bool {
        reference.multi_resolve(db).contains(element)
    }

    /// The default [`RsReference::handle_element_rename`]: renames the `referenceNameElement`.
    pub fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        todo!()
    }
}

impl RsReferenceBase<RsNode> {
    /// Replaces the identifier, quote identifier or meta variable identifier `identifier` with
    /// one named `new_name`. Invalid identifiers (e.g. file names on file rename) are ignored.
    pub fn do_rename(
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        identifier: &SyntaxElement,
        new_name: &str,
    ) {
        todo!()
    }
}
