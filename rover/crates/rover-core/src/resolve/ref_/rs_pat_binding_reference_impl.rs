//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsPatBindingReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPatBinding;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;

/// A reference of a binding that may name a constant-like item (`None` in `let None = x;`) or
/// a field (`S { field }`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsPatBindingReferenceImpl {
    base: RsReferenceBase<RsPatBinding>,
}

impl RsPatBindingReferenceImpl {
    pub fn new(element: PsiNode<RsPatBinding>) -> RsPatBindingReferenceImpl {
        RsPatBindingReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsPatBinding> {
        &self.base.element
    }
}

impl RsReference for RsPatBindingReferenceImpl {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.cached_multi_resolve(db)
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    /// Only constant-like elements and named fields can be referenced by a binding.
    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        todo!()
    }

    /// Renaming a field referenced by a shorthand field pattern `S { field }` expands it to
    /// `S { new_name: field }`.
    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        todo!()
    }
}

impl RsReferenceCached for RsPatBindingReferenceImpl {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        todo!()
    }
}
