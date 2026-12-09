//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsLabelReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLabel;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::resolve::name_resolution::resolve_label_reference;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;
use crate::resolve::ref_::rs_resolve_cache::ResolveCacheDependency;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsLabelReferenceImpl {
    base: RsReferenceBase<RsLabel>,
}

impl RsLabelReferenceImpl {
    pub fn new(element: PsiNode<RsLabel>) -> RsLabelReferenceImpl {
        RsLabelReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsLabel> {
        &self.base.element
    }
}

impl RsReference for RsLabelReferenceImpl {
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
        matches!(element, AnyRsElement::LabelDecl(_))
            && self.base.is_reference_to(db, self, element)
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

impl RsReferenceCached for RsLabelReferenceImpl {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        resolve_label_reference(db, &self.base.element, false)
    }

    fn cache_dependency(&self) -> ResolveCacheDependency {
        ResolveCacheDependency::Local
    }
}
