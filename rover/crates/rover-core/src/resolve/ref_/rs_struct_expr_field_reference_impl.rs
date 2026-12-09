//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsStructExprFieldReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsStructLiteralField;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;
use crate::resolve::ref_::rs_resolve_cache::ResolveCacheDependency;

/// A reference of a struct literal field, which names both a field and, in the shorthand form
/// `S { foo }`, a value.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsStructLiteralFieldReferenceImpl {
    base: RsReferenceBase<RsStructLiteralField>,
}

impl RsStructLiteralFieldReferenceImpl {
    pub fn new(field: PsiNode<RsStructLiteralField>) -> RsStructLiteralFieldReferenceImpl {
        RsStructLiteralFieldReferenceImpl {
            base: RsReferenceBase::new(field),
        }
    }

    pub fn element(&self) -> &PsiNode<RsStructLiteralField> {
        &self.base.element
    }
}

impl RsReference for RsStructLiteralFieldReferenceImpl {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.cached_multi_resolve(db)
    }

    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        self.base.range_in_element(db)
    }

    /// A field can reference field declarations, and a shorthand field also elements of the
    /// value namespace.
    fn is_reference_to(&self, db: &RoverDb, target: &AnyRsElement) -> bool {
        todo!()
    }

    /// Renaming the target of a shorthand field `S { foo }` expands it to
    /// `S { new_name: foo }`.
    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        todo!()
    }
}

impl RsReferenceCached for RsStructLiteralFieldReferenceImpl {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        todo!()
    }

    fn cache_dependency(&self) -> ResolveCacheDependency {
        ResolveCacheDependency::LocalAndRustStructure
    }
}
