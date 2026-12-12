//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/type/RsInlayTypeHintsProvider.kt

use std::iter;

use rover_base::bundle::RsBundle;
use rover_base::text::{TextRange, TextSize};
use rover_core::crate_::CrateRef;
use rover_core::macros::{
    RsExpandedElementPsiElementExt, RsExpandedElementRsPossibleMacroCallExt,
    RsExpandedElementSyntaxTokenExt,
};
use rover_core::psi::attr_cache::AttrCache;
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{
    CfgUtilsExt, RsCodeStatus, RsElementExt, RsPatBindingExt, RsReferenceElementBase,
    may_have_attrs,
};
use rover_core::psi::rs_file::RsFile;
use rover_core::types::infer::FoldExt;
use rover_core::types::ty::{Ty, TyInfer, TyKind};
use rover_core::types::{
    ExtensionsRsElementExt, ExtensionsRsExprExt, ExtensionsRsPatBindingExt, ExtensionsRsPatExt,
    ExtensionsRsTypeReferenceExt,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsExpr, RsForExpr, RsInferType, RsLambdaExpr, RsLetDecl, RsLetExpr, RsMacroCall, RsMatchExpr,
    RsPat, RsPatBinding,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

use crate::framework::{InlayHint, InlayHintKind, InlayHintPresentation};
use crate::hints::type_::RsTypeHintsPresentationFactory;

/// Which type hints [`RsInlayTypeHintsProvider`] shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsInlayTypeHintsProviderSettings {
    pub show_for_variables: bool,
    pub show_for_lambdas: bool,
    pub show_for_iterators: bool,
    pub show_for_placeholders: bool,
    pub show_obvious_types: bool,
}

impl Default for RsInlayTypeHintsProviderSettings {
    fn default() -> RsInlayTypeHintsProviderSettings {
        RsInlayTypeHintsProviderSettings {
            show_for_variables: true,
            show_for_lambdas: true,
            show_for_iterators: true,
            show_for_placeholders: true,
            show_obvious_types: false,
        }
    }
}

/// Type hints for `let` bindings, match arms, closure parameters, `for` loop variables and
/// `_` placeholders in type annotations.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsInlayTypeHintsProvider;

impl RsInlayTypeHintsProvider {
    const KEY: &'static str = "rust.type.hints";

    pub const PREVIEW_TEXT: &'static str = concat!(
        "struct Foo<T1, T2, T3> { x: T1, y: T2, z: T3 }\n",
        "\n",
        "fn main() {\n",
        "    let foo = Foo { x: 1, y: \"abc\", z: true };\n",
        "}",
    );

    pub fn key(&self) -> &'static str {
        Self::KEY
    }

    pub fn name(&self) -> String {
        RsBundle::message("settings.rust.inlay.hints.title.types", &[])
    }

    pub fn preview_text(&self) -> Option<&'static str> {
        Some(Self::PREVIEW_TEXT)
    }

    pub fn kind(&self) -> InlayHintKind {
        InlayHintKind::Type
    }

    pub fn create_settings(&self) -> RsInlayTypeHintsProviderSettings {
        RsInlayTypeHintsProviderSettings::default()
    }

    pub fn get_collector_for<'db>(
        &self,
        db: &'db RoverDb,
        file: &RsFile,
        settings: RsInlayTypeHintsProviderSettings,
    ) -> RsInlayTypeHintsCollector<'db> {
        RsInlayTypeHintsCollector {
            db,
            file: file.clone(),
            crate_: Some(file.containing_crate(db)),
            settings,
            type_hints_factory: RsTypeHintsPresentationFactory::new(
                db,
                settings.show_obvious_types,
            ),
            sink: Vec::new(),
        }
    }

    /// Runs the collector over every element of `file` intersecting `range` (the whole file if
    /// `None`) and returns the collected hints.
    pub fn collect_hints(
        &self,
        db: &RoverDb,
        file: &RsFile,
        settings: RsInlayTypeHintsProviderSettings,
        range: Option<TextRange>,
    ) -> Vec<InlayHint> {
        let mut collector = self.get_collector_for(db, file, settings);
        for node in descendants_intersecting(&file.syntax(db), range) {
            collector.collect(&PsiNode::new(RsNode::from(node)));
        }
        collector.into_hints()
    }
}

/// Collects the type hints of one file, element by element.
pub struct RsInlayTypeHintsCollector<'db> {
    db: &'db RoverDb,
    file: RsFile,
    crate_: Option<CrateRef>,
    settings: RsInlayTypeHintsProviderSettings,
    type_hints_factory: RsTypeHintsPresentationFactory<'db>,
    sink: Vec<InlayHint>,
}

impl<'db> RsInlayTypeHintsCollector<'db> {
    /// Collects the hints of `element` (not of its children). Returns whether the traversal
    /// should continue.
    pub fn collect(&mut self, element: &PsiNode<RsNode>) -> bool {
        if self.db.is_dumb_mode() {
            return true;
        }

        if let Some(call) = element.cast::<RsMacroCall>() {
            self.process_macro_call(&call);
        }
        if self.settings.show_for_variables {
            self.present_variable(element, false);
        }
        if self.settings.show_for_lambdas {
            self.present_lambda(element, false);
        }
        if self.settings.show_for_iterators {
            self.present_iterator(element, false);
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

    fn process_macro_call(&mut self, call: &PsiNode<RsMacroCall>) {
        let db = self.db;
        if call.get_code_status(db, self.crate_.as_ref()) == RsCodeStatus::CfgDisabled {
            return;
        }
        // continue if inside attribute macro

        // Macros with hardcoded PSI don't need special handling and thus are ignored here
        let Some(macro_body) = call.syntax_node(db).macro_argument() else {
            return;
        };
        for element in macro_body.syntax().descendants_with_tokens() {
            let Some(leaf) = element.into_token() else {
                continue;
            };
            let Some(kind) = SyntaxKind::from_raw(leaf.kind()) else {
                continue;
            };
            match kind {
                SyntaxKind::LET | SyntaxKind::MATCH => {
                    if !self.settings.show_for_variables {
                        continue;
                    }
                    let Some(parent_expanded) = self
                        .single_expansion(&leaf)
                        .and_then(|expanded| node_of(expanded.parent()?))
                    else {
                        continue;
                    };
                    self.present_variable(&parent_expanded, true);
                }
                SyntaxKind::FOR => {
                    if !self.settings.show_for_iterators {
                        continue;
                    }
                    let Some(parent_expanded) = self
                        .single_expansion(&leaf)
                        .and_then(|expanded| node_of(expanded.parent()?))
                        .filter(|parent| parent.kind() == SyntaxKind::FOR_EXPR)
                    else {
                        continue;
                    };
                    self.present_iterator(&parent_expanded, true);
                }
                SyntaxKind::OR => {
                    if !self.settings.show_for_lambdas {
                        continue;
                    }
                    let Some(leaf_expanded) = self.single_expansion(&leaf) else {
                        continue;
                    };
                    let Some(value_parameter_list) = leaf_expanded
                        .parent()
                        .filter(|parent| parent.kind() == SyntaxKind::VALUE_PARAMETER_LIST.raw())
                    else {
                        continue;
                    };
                    // Handle expansion only if `leaf` is first `|`
                    let first_or = value_parameter_list
                        .children_with_tokens()
                        .filter_map(SyntaxElement::into_token)
                        .find(|token| token.kind() == SyntaxKind::OR.raw());
                    if first_or.as_ref() != Some(&leaf_expanded) {
                        continue;
                    }
                    let Some(lambda_expr) = value_parameter_list
                        .parent()
                        .and_then(node_of)
                        .filter(|parent| parent.kind() == SyntaxKind::LAMBDA_EXPR)
                    else {
                        continue;
                    };
                    self.present_lambda(&lambda_expr, true);
                }
                _ => {}
            }
        }
    }

    fn single_expansion(&self, leaf: &SyntaxToken) -> Option<SyntaxToken> {
        let mut expansion = leaf.find_expansion_elements(self.db, &AttrCache::NoCache)?;
        if expansion.len() == 1 {
            expansion.pop()
        } else {
            None
        }
    }

    fn present_variable(&mut self, element: &PsiNode<RsNode>, is_expanded: bool) {
        let db = self.db;
        match element.kind() {
            SyntaxKind::LET_DECL => {
                let Some(declaration) = element.cast::<RsLetDecl>() else {
                    return;
                };
                if self.settings.show_for_placeholders {
                    self.present_type_placeholders(&declaration, is_expanded);
                }

                if declaration.type_reference(db).is_some() {
                    return;
                }

                let Some(pat) = declaration.syntax_node(db).pat() else {
                    return;
                };
                let expr = declaration.expr(db);
                self.present_type_for_pat(&PsiNode::new(pat), expr.as_ref(), is_expanded);
            }
            SyntaxKind::LET_EXPR => {
                let Some(let_expr) = element.cast::<RsLetExpr>() else {
                    return;
                };
                let Some(pat) = let_expr.syntax_node(db).pat() else {
                    return;
                };
                let expr = let_expr.expr(db);
                self.present_type_for_pat(&PsiNode::new(pat), expr.as_ref(), is_expanded);
            }
            SyntaxKind::MATCH_EXPR => {
                let Some(match_expr) = element.cast::<RsMatchExpr>() else {
                    return;
                };
                let expr = match_expr.expr(db);
                let Some(body) = match_expr.syntax_node(db).match_body() else {
                    return;
                };
                for arm in body.match_arm_list() {
                    let Some(pat) = arm.pat() else {
                        continue;
                    };
                    self.present_type_for_pat(&PsiNode::new(pat), expr.as_ref(), is_expanded);
                }
            }
            _ => {}
        }
    }

    fn present_type_placeholders(&mut self, declaration: &PsiNode<RsLetDecl>, is_expanded: bool) {
        let db = self.db;
        // optimization - skip processing if no type placeholders
        let Some(type_reference) = declaration.type_reference(db) else {
            return;
        };
        if type_reference
            .descendant_of_type_or_self::<PsiNode<RsInferType>>(db)
            .is_none()
        {
            return;
        }

        let Some(expanded_declaration) =
            declaration
                .find_expanded_by_leaf(db, self.crate_.as_ref(), |it| it.syntax_node(db).let_())
        else {
            return;
        };
        if is_expanded {
            debug_assert!(*declaration == expanded_declaration);
        }
        let Some(pat) = expanded_declaration.syntax_node(db).pat() else {
            return;
        };
        let inferred_type = PsiNode::new(pat).type_(db);
        let Some(type_reference) = expanded_declaration.type_reference(db) else {
            return;
        };
        let formal_type = type_reference.raw_type(db);
        let Some(placeholders) = placeholders(db, &type_reference, &formal_type) else {
            return;
        };

        let lookup = expanded_declaration.impl_lookup(db);
        let infer = lookup.ctx();
        let _ = infer.combine_types(&inferred_type, &formal_type);

        for (raw_type, type_element) in placeholders {
            let type_ = infer.resolve_type_vars_if_possible(&raw_type);
            if matches!(type_.kind(), TyKind::Infer(_)) || type_.is_unknown() {
                continue;
            }

            let offset = if *declaration != expanded_declaration {
                // hints inside attribute macro call
                type_element
                    .find_element_expanded_from(db, true)
                    .map(|leaf| leaf.text_range().end())
            } else if is_expanded {
                // hints inside function-like macro call
                find_original_offset(db, &type_element.syntax(db).into(), &self.file)
            } else {
                Some(type_element.text_range().end())
            };
            let Some(offset) = offset else {
                return;
            };
            self.add_hint(offset, &type_);
        }
    }

    fn present_lambda(&mut self, element: &PsiNode<RsNode>, is_expanded: bool) {
        let db = self.db;
        let Some(lambda) = element.cast::<RsLambdaExpr>() else {
            return;
        };

        let Some(parameters) = lambda.value_parameter_list(db) else {
            return;
        };
        for parameter in parameters.value_parameter_list(db) {
            if parameter.type_reference(db).is_some() {
                continue;
            }
            let Some(pat) = parameter.syntax_node(db).pat() else {
                continue;
            };
            self.present_type_for_pat(&PsiNode::new(pat), None, is_expanded);
        }
    }

    fn present_iterator(&mut self, element: &PsiNode<RsNode>, is_expanded: bool) {
        let Some(for_expr) = element.cast::<RsForExpr>() else {
            return;
        };

        let Some(pat) = for_expr.syntax_node(self.db).pat() else {
            return;
        };
        self.present_type_for_pat(&PsiNode::new(pat), None, is_expanded);
    }

    fn present_type_for_pat(
        &mut self,
        pat: &PsiNode<RsPat>,
        expr: Option<&PsiNode<RsExpr>>,
        is_expanded: bool,
    ) {
        let db = self.db;
        if !self.settings.show_obvious_types {
            let declaration = expr.and_then(|expr| expr.declaration(db));
            if is_obvious(db, pat, declaration.as_ref()) {
                return;
            }
        }

        for binding in pat.descendants_of_type::<PsiNode<RsPatBinding>>(db) {
            if binding
                .reference_name(db)
                .is_some_and(|name| name.starts_with('_'))
            {
                continue;
            }
            self.present_type_for_binding(&binding, is_expanded);
        }
    }

    fn present_type_for_binding(&mut self, binding: &PsiNode<RsPatBinding>, is_expanded: bool) {
        let db = self.db;
        let Some(binding_expanded) =
            binding.find_expanded_by_leaf(db, self.crate_.as_ref(), |it| {
                it.syntax_node(db).identifier()
            })
        else {
            return;
        };
        if binding_expanded.is_reference_to_constant(db) {
            return;
        }
        let type_ = binding_expanded.type_(db);
        if type_.is_unknown() {
            return;
        }

        let offset = if is_expanded {
            debug_assert!(*binding == binding_expanded);
            let Some(identifier) = binding.syntax_node(db).identifier() else {
                return;
            };
            let Some(offset) = find_original_offset(db, &identifier.into(), &self.file) else {
                return;
            };
            offset
        } else {
            binding.text_range().end()
        };
        self.add_hint(offset, &type_);
    }

    fn add_hint(&mut self, offset: TextSize, type_: &Ty) {
        let presentation = with_disable_action(self.type_hints_factory.type_hint(type_));
        self.sink.push(InlayHint {
            offset,
            kind: InlayHintKind::Type,
            presentation,
            padding_left: true,
            padding_right: false,
            relates_to_preceding_text: false,
        });
    }
}

/// The context menu disabling the provider has no headless counterpart; the inset is the
/// `padding_left` of the hint.
fn with_disable_action(presentation: InlayHintPresentation) -> InlayHintPresentation {
    presentation
}

/// Don't show hints in such cases:
///
/// `let a = MyEnum::A(42);`
/// `let b = MyStruct { x: 42 };`
fn is_obvious(_db: &RoverDb, pat: &PsiNode<RsPat>, declaration: Option<&AnyRsElement>) -> bool {
    match declaration.map(PsiElement::kind) {
        Some(SyntaxKind::STRUCT_ITEM | SyntaxKind::ENUM_VARIANT) => {
            pat.kind() == SyntaxKind::PAT_IDENT
        }
        _ => false,
    }
}

fn node_of(node: rover_syntax::red::SyntaxNode) -> Option<PsiNode<RsNode>> {
    Some(PsiNode::new(RsNode::from(node)))
}

/// The `_` placeholders of `formal_type`, the lowered `type_reference`, with the nodes they
/// are lowered from.
fn placeholders(
    db: &RoverDb,
    type_reference: &PsiNode<rover_syntax::generated::nodes::RsTypeReference>,
    formal_type: &Ty,
) -> Option<Vec<(Ty, PsiNode<RsInferType>)>> {
    let type_vars: Vec<Ty> = formal_type
        .collect_infer_tys()
        .into_iter()
        .filter(|infer| matches!(infer, TyInfer::TyVar(_)))
        .map(Ty::from)
        .collect();
    let infer_types: Vec<PsiNode<RsInferType>> = type_reference
        .syntax(db)
        .descendants()
        .filter_map(RsInferType::cast)
        .map(PsiNode::new)
        .collect();
    (type_vars.len() == infer_types.len()).then(|| type_vars.into_iter().zip(infer_types).collect())
}

/// For `anchor` expanded from a function-like macro call, finds the corresponding offset in
/// `original_file`, but only if the macro body has enough context for showing hints:
///
/// `foo1! { let x = 1; }` expanded to `let x = 1;` - show hints
/// `foo2!(x, 1)` expanded to `let x = 1;` - don't show hints
fn find_original_offset(
    db: &RoverDb,
    anchor: &SyntaxElement,
    original_file: &RsFile,
) -> Option<TextSize> {
    // Expansion:
    // ... let x = 1; ...
    // ~~~~~~~~ offset2
    //         ^ anchor
    //     ~~~~~~~~~~ range2
    //
    // Original file:
    // ... foo! { let x = 1; } ...
    // ~~~~~~~~~~~~~~~ offset1
    //            ~~~~~~~~~~ range1
    let parent = anchor.parent()?.ancestors().find(|node| {
        [
            SyntaxKind::LET_DECL,
            SyntaxKind::LET_EXPR,
            SyntaxKind::MATCH_ARM,
            SyntaxKind::FOR_EXPR,
            SyntaxKind::LAMBDA_EXPR,
        ]
        .iter()
        .any(|kind| node.kind() == kind.raw())
    })?;
    let offset2 = anchor.text_range().end();
    let range2 = parent.text_range();
    debug_assert!(range2.start() <= offset2 && offset2 <= range2.end());

    let call = match anchor {
        SyntaxElement::Token(token) => token.find_macro_call_expanded_from_non_recursive(db),
        SyntaxElement::Node(node) => {
            PsiNode::new(RsNode::from(node.clone())).find_macro_call_expanded_from_non_recursive(db)
        }
    }?;
    let range1 = call.map_range_from_expansion_to_call_body_strict(db, range2)?;
    let offset1 = range1.start() + (offset2 - range2.start());
    // Check that `offset1` is expanded only once.
    // Ideally, we should check that `range1` is expanded only once.
    let leaf = original_file
        .syntax(db)
        .token_at_offset(offset1)
        .right_biased()?;
    let expansion = leaf.find_expansion_elements(db, &AttrCache::NoCache)?;
    (expansion.len() == 1).then_some(offset1)
}

pub trait RsInlayTypeHintsProviderExt: Sized {
    /// The element itself, or, if it is under an attribute procedural macro, its counterpart in
    /// the expansion, found through the expansion of its leaf `get_leaf`. `None` if the element
    /// is disabled by cfg or can't be mapped to the expansion.
    fn find_expanded_by_leaf(
        &self,
        db: &RoverDb,
        explicit_crate: Option<&CrateRef>,
        get_leaf: impl FnOnce(&Self) -> Option<SyntaxToken>,
    ) -> Option<Self>;
}

impl<N: AstNode> RsInlayTypeHintsProviderExt for PsiNode<N> {
    fn find_expanded_by_leaf(
        &self,
        db: &RoverDb,
        explicit_crate: Option<&CrateRef>,
        get_leaf: impl FnOnce(&Self) -> Option<SyntaxToken>,
    ) -> Option<Self> {
        if self
            .as_ast()
            .is_some_and(|node| is_outside_attributes(node.syntax()))
        {
            return self.cast::<N>();
        }
        match self.get_code_status(db, explicit_crate) {
            RsCodeStatus::CfgDisabled => None,
            RsCodeStatus::AttrProcMacroCall => {
                let mut expansion =
                    get_leaf(self)?.find_expansion_elements(db, &AttrCache::NoCache)?;
                if expansion.len() != 1 {
                    return None;
                }
                let leaf_expanded = expansion.pop()?;
                N::cast(leaf_expanded.parent()?).map(PsiNode::new)
            }
            _ => self.cast::<N>(),
        }
    }
}

/// Whether neither `node` nor its ancestors may have attributes, so that the status of its code
/// is [`RsCodeStatus::Code`]: no `#[cfg()]` disables it and no attribute macro expands it.
pub fn is_outside_attributes(node: &SyntaxNode) -> bool {
    node.ancestors()
        .all(|it| it.kind() != SyntaxKind::META_ITEM.raw() && !may_have_attrs(&it))
}

/// The nodes of the subtree of `root` intersecting `range` (all of them if `None`) in preorder.
/// The subtrees of the other nodes are skipped.
pub fn descendants_intersecting(
    root: &SyntaxNode,
    range: Option<TextRange>,
) -> impl Iterator<Item = SyntaxNode> + use<> {
    let root = root.clone();
    let intersecting = move |mut node: Option<SyntaxNode>| {
        let Some(range) = range else {
            return node;
        };
        while let Some(it) = node {
            let it_range = it.text_range();
            if it_range.intersects(range) {
                return Some(it);
            }
            if it_range.start() > range.end() {
                return None;
            }
            node = it.next_sibling();
        }
        None
    };
    let first = intersecting(Some(root.clone()));
    iter::successors(first, move |node| {
        if let Some(child) = intersecting(node.first_child()) {
            return Some(child);
        }
        let mut node = node.clone();
        while node != root {
            if let Some(sibling) = intersecting(node.next_sibling()) {
                return Some(sibling);
            }
            node = node.parent()?;
        }
        None
    })
}
