//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsPatBindingReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsPatBinding;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{RsElementExt, RsReferenceElementBase};
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::resolve::name_resolution::process_pat_binding_resolve_variants;
use crate::resolve::processors::collect_resolve_variants;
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
        if !element.is_constant_like(db) && !matches!(element, AnyRsElement::NamedFieldDecl(_)) {
            return false;
        }
        self.base.is_reference_to(db, self, element)
    }

    /// Renaming a field referenced by a shorthand field pattern `S { field }` expands it to
    /// `S { new_name: field }`.
    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        let element = &self.base.element;
        let in_pat_field = element
            .parent(db)
            .is_some_and(|parent| parent.kind() == SyntaxKind::PAT_FIELD);
        if !in_pat_field {
            self.base.handle_element_rename(db, editor, new_name);
            return;
        }
        let new_pat_field = RsPsiFactory::new().create_pat_field_full(new_name, &element.text(db));
        editor.replace(element.syntax(db), new_pat_field.syntax().clone());
    }
}

impl RsReferenceCached for RsPatBindingReferenceImpl {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let element = &self.base.element;
        collect_resolve_variants(db, element.reference_name(db).as_deref(), |processor| {
            process_pat_binding_resolve_variants(db, element, false, processor)
        })
    }
}
