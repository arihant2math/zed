//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/type/RsChainMethodTypeHintsProvider.kt

use std::cell::OnceCell;

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::crate_::CrateRef;
use rover_core::macros::RsExpandedElementSyntaxTokenExt;
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    CfgUtilsExt, PsiElementExt, RsCodeStatus, RsElementExt, RsMethodOrFieldExt,
};
use rover_core::psi::rs_file::RsFile;
use rover_core::resolve::ImplLookup;
use rover_core::types::ty::{Ty, TyAnon};
use rover_core::types::{BoundElement, ExtensionsRsElementExt, ExtensionsRsExprExt, TraitRef};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsMethodCall, RsTraitItem};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_COMMENTS;

use crate::framework::{InlayHint, InlayHintKind, InlayHintPresentation};
use crate::hints::type_::{
    RsTypeHintsPresentationFactory, descendants_intersecting, is_outside_attributes,
};

/// Which method chain hints [`RsChainMethodTypeHintsProvider`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsChainMethodTypeHintsProviderSettings {
    pub show_same_consecutive_types: bool,
    /// Show `impl Iterator<Item = …>` instead of the concrete type of an iterator.
    pub iterator_special_case: bool,
}

impl Default for RsChainMethodTypeHintsProviderSettings {
    fn default() -> RsChainMethodTypeHintsProviderSettings {
        RsChainMethodTypeHintsProviderSettings {
            show_same_consecutive_types: true,
            iterator_special_case: true,
        }
    }
}

/// Type hints at the end of the lines of a method call chain split over several lines.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsChainMethodTypeHintsProvider;

impl RsChainMethodTypeHintsProvider {
    pub const KEY: &'static str = "chain-method.hints";

    pub fn key(&self) -> &'static str {
        Self::KEY
    }

    pub fn name(&self) -> String {
        RsBundle::message("settings.rust.inlay.hints.title.method.chains", &[])
    }

    pub fn preview_text(&self) -> Option<&'static str> {
        None
    }

    pub fn kind(&self) -> InlayHintKind {
        InlayHintKind::Chaining
    }

    pub fn create_settings(&self) -> RsChainMethodTypeHintsProviderSettings {
        RsChainMethodTypeHintsProviderSettings::default()
    }

    pub fn get_collector_for<'db>(
        &self,
        db: &'db RoverDb,
        file: &RsFile,
        settings: RsChainMethodTypeHintsProviderSettings,
    ) -> RsChainMethodTypeHintsCollector<'db> {
        RsChainMethodTypeHintsCollector {
            db,
            file: file.clone(),
            crate_: Some(file.containing_crate(db)),
            settings,
            type_hints_factory: RsTypeHintsPresentationFactory::new(db, true),
            lookup_and_iterator_trait: OnceCell::new(),
            sink: Vec::new(),
        }
    }

    /// Runs the collector over every element of `file` intersecting `range` (the whole file if
    /// `None`) and returns the collected hints.
    pub fn collect_hints(
        &self,
        db: &RoverDb,
        file: &RsFile,
        settings: RsChainMethodTypeHintsProviderSettings,
        range: Option<TextRange>,
    ) -> Vec<InlayHint> {
        let mut collector = self.get_collector_for(db, file, settings);
        let root = file.psi_node().syntax(db);
        for node in descendants_intersecting(&root, range) {
            collector.collect(&PsiNode::new(RsNode::from(node)));
        }
        collector.into_hints()
    }
}

type LookupAndIteratorTrait<'db> = (
    Option<ImplLookup<'db>>,
    Option<BoundElement<PsiNode<RsTraitItem>>>,
);

/// Collects the method chain hints of one file, element by element.
pub struct RsChainMethodTypeHintsCollector<'db> {
    db: &'db RoverDb,
    file: RsFile,
    crate_: Option<CrateRef>,
    settings: RsChainMethodTypeHintsProviderSettings,
    type_hints_factory: RsTypeHintsPresentationFactory<'db>,
    /// The lookup and the `Iterator` trait of the file, computed on the first method chain.
    lookup_and_iterator_trait: OnceCell<LookupAndIteratorTrait<'db>>,
    sink: Vec<InlayHint>,
}

impl<'db> RsChainMethodTypeHintsCollector<'db> {
    /// Collects the hints of `element` (not of its children). Returns whether the traversal
    /// should continue.
    pub fn collect(&mut self, element: &PsiNode<RsNode>) -> bool {
        let db = self.db;
        if db.is_dumb_mode() {
            return true;
        }
        let Some(element) = element.cast::<RsMethodCall>() else {
            return true;
        };
        if !is_last_in_chain(db, &element) {
            return true;
        }
        let is_attr_proc_macro = if element
            .as_ast()
            .is_some_and(|node| is_outside_attributes(node.syntax()))
        {
            false
        } else {
            match element.get_code_status(db, self.crate_.as_ref()) {
                RsCodeStatus::CfgDisabled => return true,
                RsCodeStatus::AttrProcMacroCall => true,
                _ => false,
            }
        };

        let chain = collect_chain(db, &element);
        let chain_expanded = if is_attr_proc_macro {
            match collect_expanded_chain(db, &element) {
                Some(expanded) if expanded.len() == chain.len() => expanded,
                _ => return true,
            }
        } else {
            chain.clone()
        };

        let (lookup, iterator) = self.lookup_and_iterator_trait.get_or_init(|| {
            let (lookup, items) = self.file.impl_lookup_and_known_items(db);
            let iterator = items.iterator(db).map(BoundElement::new);
            (Some(lookup), iterator)
        });

        let mut hints = Vec::new();
        let mut last_type: Option<Ty> = None;
        let len = chain.len();
        for (call, call_expanded) in chain.iter().zip(&chain_expanded).take(len - 1) {
            if !is_last_on_line_rs_method_call(db, call) {
                continue;
            }
            let type_ = self.normalize_type(
                &method_call_type(db, call_expanded),
                lookup.as_ref(),
                iterator.as_ref(),
            );
            if !type_.is_unknown() {
                if self.settings.show_same_consecutive_types
                    || !type_.is_equivalent_to(last_type.as_ref())
                {
                    hints.push((call.clone(), type_.clone()));
                }
                last_type = Some(type_);
            }
        }
        for (call, type_) in hints {
            self.present_type_for_method_call(&call, &type_);
        }
        true
    }

    /// The hints collected so far.
    pub fn hints(&self) -> &[InlayHint] {
        &self.sink
    }

    pub fn into_hints(self) -> Vec<InlayHint> {
        self.sink
    }

    fn present_type_for_method_call(&mut self, call: &PsiNode<RsMethodCall>, type_: &Ty) {
        let presentation = with_disable_action(self.type_hints_factory.type_hint(type_));
        self.sink.push(InlayHint {
            offset: call.end_offset(),
            kind: InlayHintKind::Chaining,
            presentation,
            padding_left: true,
            padding_right: false,
            relates_to_preceding_text: true,
        });
    }

    /// Returns a fake `impl Iterator<Item = ...>` type if `type_` implements the `Iterator` trait
    /// and the `iterator_special_case` setting is enabled.
    fn normalize_type(
        &self,
        type_: &Ty,
        lookup: Option<&ImplLookup<'db>>,
        iterator_trait: Option<&BoundElement<PsiNode<RsTraitItem>>>,
    ) -> Ty {
        let Some(iterator_trait) = iterator_trait.filter(|_| self.settings.iterator_special_case)
        else {
            return type_.clone();
        };
        let Some(assoc) = lookup.and_then(|lookup| {
            lookup.select_all_projections_strict(&TraitRef::new(
                type_.clone(),
                iterator_trait.clone(),
            ))
        }) else {
            return type_.clone();
        };
        let bound = BoundElement::with_subst_and_assoc(
            iterator_trait.element.clone(),
            iterator_trait.subst.clone(),
            assoc,
        );
        TyAnon::new(self.db, None, vec![bound]).into()
    }
}

/// The context menu disabling the provider has no headless counterpart; the inset is the
/// `padding_left` of the hint.
fn with_disable_action(presentation: InlayHintPresentation) -> InlayHintPresentation {
    presentation
}

fn is_last_in_chain(db: &RoverDb, call: &PsiNode<RsMethodCall>) -> bool {
    let dot_expr = call.parent_dot_expr(db);
    let parent_is_dot_expr = dot_expr
        .parent(db)
        .is_some_and(|parent| parent.kind() == SyntaxKind::DOT_EXPR);
    !parent_is_dot_expr
        && dot_expr
            .expr(db)
            .is_some_and(|expr| expr.child_of_type::<PsiNode<RsMethodCall>>(db).is_some())
}

fn is_last_on_line_rs_method_call(db: &RoverDb, call: &PsiNode<RsMethodCall>) -> bool {
    is_last_on_line_psi_element(&call.parent_dot_expr(db).syntax(db).into())
}

fn is_last_on_line_psi_element(element: &SyntaxElement) -> bool {
    let mut sibling = element.next_sibling_or_token();
    while let Some(current) = sibling {
        let kind = current.kind();
        if kind == SyntaxKind::WHITE_SPACE.raw() {
            if current.text().contains('\n') {
                return true;
            }
        } else if !RS_COMMENTS.contains(kind) {
            return false;
        }
        sibling = current.next_sibling_or_token();
    }
    false
}

fn method_call_type(db: &RoverDb, call: &PsiNode<RsMethodCall>) -> Ty {
    call.parent_dot_expr(db)
        .cast::<RsExpr>()
        .map_or_else(Ty::unknown, |expr| expr.type_(db))
}

fn collect_chain(db: &RoverDb, call: &PsiNode<RsMethodCall>) -> Vec<PsiNode<RsMethodCall>> {
    let mut chain = Vec::new();
    let mut current = call.clone();
    loop {
        chain.push(current.clone());
        let next = current
            .parent_dot_expr(db)
            .expr(db)
            .and_then(|expr| expr.child_of_type::<PsiNode<RsMethodCall>>(db));
        match next {
            Some(next) => current = next,
            None => break,
        }
    }
    chain.reverse();
    chain
}

fn collect_expanded_chain(
    db: &RoverDb,
    call: &PsiNode<RsMethodCall>,
) -> Option<Vec<PsiNode<RsMethodCall>>> {
    let leaf = call.syntax_node(db).identifier()?;
    let mut expanded = leaf
        .find_expansion_elements(db, &AttrCache::NoCache)?
        .into_iter();
    let leaf_expanded = expanded.next().filter(|_| expanded.next().is_none())?;
    let call_expanded = RsMethodCall::cast(leaf_expanded.parent()?)?;
    Some(collect_chain(db, &PsiNode::new(call_expanded)))
}
