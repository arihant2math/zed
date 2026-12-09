//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/resolve/ref/RsIndexExprReferenceImpl.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsBinaryExpr, RsFunction, RsIndexExpr};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{
    BinaryOperator, CfgUtilsExt, RsExprRsBinaryExprExt, RsGenericDeclarationExt, RsIndexExprExt,
    RsMembersAbstractablesExt, RsNamedElement, RsTraitOrImplExt,
};
use crate::resolve::ref_::rs_reference::RsReference;
use crate::resolve::ref_::rs_reference_base::RsReferenceBase;
use crate::resolve::ref_::rs_reference_cached::RsReferenceCached;
use crate::resolve::ref_::rs_resolve_cache::ResolveCacheDependency;
use crate::types::extensions::{ExtensionsRsElementExt, ExtensionsRsExprExt};
use crate::types::trait_ref::TraitRef;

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
        let node = self.base.element.syntax_node(db);
        let start = node.syntax().text_range().start();
        [node.lbrack(), node.rbrack()]
            .into_iter()
            .flatten()
            .map(|bracket| {
                let range = bracket.text_range();
                TextRange::new(range.start() - start, range.end() - start)
            })
            .collect()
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
        let element = &self.base.element;
        let is_maybe_mutable_context = element
            .parent(db)
            .and_then(|parent| parent.cast::<RsBinaryExpr>())
            .is_some_and(|parent| {
                matches!(parent.operator_type(db), BinaryOperator::Assignment(_))
                    && parent
                        .left(db)
                        .is_some_and(|left| left.node_key() == element.node_key())
            });

        find_index_function(db, element, is_maybe_mutable_context)
            .filter(|function| function.exists_after_expansion(db))
            .map(AnyRsElement::Function)
            .into_iter()
            .collect()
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
    let container = element.container_expr(db);
    let index = element.index_expr(db)?;

    let (lookup, items) = element.impl_lookup_and_known_items(db);

    let mut candidates = [
        (items.index(db), "index"),
        (items.index_mut(db), "index_mut"),
    ];
    if prefer_mutable {
        candidates.reverse();
    }

    let (trait_, function_name) = candidates.into_iter().next()?;
    let trait_ = trait_?;
    let trait_ref = TraitRef::new(
        container.type_(db),
        trait_.with_subst(db, &[index.type_(db)]),
    );
    let impl_ = lookup.select(&trait_ref, 0).ok()?.impl_;
    impl_
        .expanded_members(db)
        .functions()
        .into_iter()
        .find(|function| function.name(db).as_deref() == Some(function_name))
}
