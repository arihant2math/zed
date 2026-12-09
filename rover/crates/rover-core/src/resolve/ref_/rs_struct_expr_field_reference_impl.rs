//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsStructExprFieldReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsStructLiteralField;
use rover_syntax::literal::escape_identifier_if_needed;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, AnyRsNamedElement, PsiNode};
use crate::psi::ext::{RsReferenceElementBase, RsStructLiteralFieldExt};
use crate::psi::rs_psi_factory::RsPsiFactory;
use crate::resolve::name_resolution::process_struct_literal_field_resolve_variants;
use crate::resolve::namespace::NamespaceRsNamedElementExt;
use crate::resolve::processors::collect_resolve_variants;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;
use crate::resolve::ref_::rs_resolve_cache::ResolveCacheDependency;
use crate::resolve::scope_entry::Namespaces;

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
        let can_be_reference_to = matches!(
            target,
            AnyRsElement::NamedFieldDecl(_) | AnyRsElement::TupleFieldDecl(_)
        ) || self.base.element.is_shorthand(db)
            && target
                .cast::<AnyRsNamedElement>()
                .is_some_and(|named| named.namespaces(db).contains(Namespaces::VALUES));
        can_be_reference_to && self.base.is_reference_to(db, self, target)
    }

    /// Renaming the target of a shorthand field `S { foo }` expands it to
    /// `S { new_name: foo }`.
    fn handle_element_rename(&self, db: &RoverDb, editor: &mut SyntaxEditor, new_name: &str) {
        let element = &self.base.element;
        if !element.is_shorthand(db) {
            self.base.handle_element_rename(db, editor, new_name);
            return;
        }
        let syntax = element.syntax_node(db);
        let Some(identifier) = syntax.identifier() else {
            return;
        };
        let factory = RsPsiFactory::new();
        let new_ident = factory.create_identifier(&escape_identifier_if_needed(new_name));
        let init_expression = factory.create_expression(identifier.text());
        let parent = syntax.syntax().clone();
        editor.replace(identifier, new_ident);
        editor.append_child(&parent, factory.create_colon());
        editor.append_child(&parent, factory.create_whitespace(" "));
        editor.append_child(&parent, init_expression.syntax().clone());
    }
}

impl RsReferenceCached for RsStructLiteralFieldReferenceImpl {
    fn resolve_inner(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let element = &self.base.element;
        collect_resolve_variants(db, element.reference_name(db).as_deref(), |processor| {
            process_struct_literal_field_resolve_variants(db, element, false, processor)
        })
    }

    fn cache_dependency(&self) -> ResolveCacheDependency {
        ResolveCacheDependency::LocalAndRustStructure
    }
}
