//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsIndexExprReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsIndexExpr};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;
use crate::resolve::ref_::rs_resolve_cache::ResolveCacheDependency;

/// A reference of an index expression `a[i]` to the `Index::index` or `IndexMut::index_mut`
/// function it calls. The reference covers both brackets.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsIndexExprReferenceImpl {
    base: RsReferenceBase<RsIndexExpr>,
}

impl RsIndexExprReferenceImpl {
    pub fn new(element: PsiNode<RsIndexExpr>) -> RsIndexExprReferenceImpl {
        RsIndexExprReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsIndexExpr> {
        &self.base.element
    }

    /// The ranges of the brackets relative to the element, IntelliJ's
    /// `MultiRangeReference.getRanges`.
    pub fn ranges(&self, db: &RoverDb) -> Vec<TextRange> {
        todo!()
    }
}

impl RsReference for RsIndexExprReferenceImpl {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.cached_multi_resolve(db)
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        self.base.is_reference_to(db, self, element)
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

impl RsReferenceCached for RsIndexExprReferenceImpl {
    /// Assumes that `IndexMut` is used if the indexed expression is the left side of an
    /// assignment.
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        todo!()
    }

    fn cache_dependency(&self) -> ResolveCacheDependency {
        ResolveCacheDependency::LocalAndRustStructure
    }
}

/// The function implementing either `Index` or `IndexMut` for the index expression `element`.
/// `IndexMut` is tried first if `prefer_mutable` is true.
pub fn find_index_function(
    db: &RoverDb,
    element: &PsiNode<RsIndexExpr>,
    prefer_mutable: bool,
) -> Option<PsiNode<RsFunction>> {
    todo!()
}
