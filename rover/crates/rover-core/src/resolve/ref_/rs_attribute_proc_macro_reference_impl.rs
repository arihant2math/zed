//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsAttributeProcMacroReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::RsReferenceElementBase;
use crate::resolve::name_resolution::process_proc_macro_resolve_variants;
use crate::resolve::processors::collect_resolve_variants;
use crate::resolve::ref_::rs_path_reference::RsPathReference;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsAttributeProcMacroReferenceImpl {
    base: RsReferenceBase<RsPath>,
}

impl RsAttributeProcMacroReferenceImpl {
    pub fn new(element: PsiNode<RsPath>) -> RsAttributeProcMacroReferenceImpl {
        RsAttributeProcMacroReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsPath> {
        &self.base.element
    }
}

impl RsReference for RsAttributeProcMacroReferenceImpl {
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
        matches!(element, AnyRsElement::Function(_)) && self.base.is_reference_to(db, self, element)
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

impl RsReferenceCached for RsAttributeProcMacroReferenceImpl {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let element = &self.base.element;
        let name = element.reference_name(db);
        collect_resolve_variants(db, name.as_deref(), |processor| {
            process_proc_macro_resolve_variants(db, element, processor, false)
        })
    }
}

impl RsPathReference for RsAttributeProcMacroReferenceImpl {
    fn path(&self) -> PsiNode<RsPath> {
        self.base.element.clone()
    }
}
