//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsMacroReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMacroReference;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::RsReferenceElementBase;
use crate::resolve::name_resolution::process_macro_reference_variants;
use crate::resolve::processors::collect_resolve_variants;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;
use crate::resolve::ref_::rs_resolve_cache::ResolveCacheDependency;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsMacroReferenceImpl {
    base: RsReferenceBase<RsMacroReference>,
}

impl RsMacroReferenceImpl {
    pub fn new(element: PsiNode<RsMacroReference>) -> RsMacroReferenceImpl {
        RsMacroReferenceImpl {
            base: RsReferenceBase::new(element),
        }
    }

    pub fn element(&self) -> &PsiNode<RsMacroReference> {
        &self.base.element
    }
}

impl RsReference for RsMacroReferenceImpl {
    fn element(&self) -> AnyRsElement {
        self.base.element.clone().into()
    }

    fn multi_resolve(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        self.cached_multi_resolve(db)
    }

    /// The range of the meta variable identifier, the `referenceNameElement` of the element.
    fn range_in_element(&self, db: &RoverDb) -> TextRange {
        let element = &self.base.element;
        element
            .syntax_node(db)
            .meta_var_identifier()
            .and_then(|identifier| {
                identifier
                    .syntax()
                    .text_range()
                    .relative_to(element.text_range())
            })
            .unwrap_or(TextRange::EMPTY_RANGE)
    }

    fn is_reference_to(&self, db: &RoverDb, element: &AnyRsElement) -> bool {
        matches!(element, AnyRsElement::MacroBinding(_))
            && self.base.is_reference_to(db, self, element)
    }

    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        self.base.handle_element_rename(db, editor, new_name)
    }
}

impl RsReferenceCached for RsMacroReferenceImpl {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let element = &self.base.element;
        collect_resolve_variants(db, element.reference_name(db).as_deref(), |processor| {
            process_macro_reference_variants(db, element, processor)
        })
    }

    fn cache_dependency(&self) -> ResolveCacheDependency {
        ResolveCacheDependency::Local
    }
}
