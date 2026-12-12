//! Errors of expressions: calls, operators, conditions, blocks, ranges, literals and closures.

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use rover_core::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode,
};
use rover_core::psi::ext::*;
use rover_core::resolve::known_items::KnownItemsRsElementExt;
use rover_core::types::consts::const_::{BinaryOperator, BoolOp};
use rover_core::types::extensions::self_inference_result;
use rover_core::utils::rs_diagnostic::{
    RsDiagnostic, RsDiagnosticInspectionClass, RsDiagnosticKind,
};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayExpr, RsBinaryExpr, RsBlockExpr, RsCallExpr, RsCondition, RsConstant, RsDotExpr, RsExpr,
    RsFieldLookup, RsFunction, RsLambdaExpr, RsLetExpr, RsLitExpr, RsParenExpr, RsPat, RsPathExpr,
    RsRangeExpr, RsStructLiteralField, RsUnaryExpr, RsYieldExpr,
};
use rover_syntax::literal::{RsLiteralKind, RsLiteralKindKind};
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::fixes::add_turbofish_fix::AddTurbofishFix;
use crate::fixes::replace_box_syntax_fix::ReplaceBoxSyntaxFix;
use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{ide_fix, token_key};

use super::{Checker, boxed, element_key, is_kind, node_element};

impl Checker<'_, '_> {
    pub(super) fn check_call_expr(&mut self, call: &PsiNode<RsCallExpr>) {
        let db = self.db;
        let Some(callee) = call.expr(db) else {
            return;
        };
        let resolved = callee
            .cast::<RsPathExpr>()
            .and_then(|it| it.path(db))
            .and_then(|it| it.reference(db))
            .and_then(|it| it.resolve(db));
        self.check_not_calling_drop(resolved, node_element(&callee, db));
    }

    pub(super) fn check_dot_expr(&mut self, dot_expr: &PsiNode<RsDotExpr>) {
        let db = self.db;
        let node = dot_expr.syntax_node(db);
        if let Some(field) = node.field_lookup() {
            let field = PsiNode::new(field);
            self.check_reference_is_public(&field, dot_expr);
            self.check_unstable_attribute(&field);
        } else if let Some(method_call) = node.method_call() {
            let method_call = PsiNode::new(method_call);
            self.check_reference_is_public(&method_call, dot_expr);
            self.check_unstable_attribute(&method_call);
            let resolved = method_call.reference(db).and_then(|it| it.resolve(db));
            let element = match method_call.syntax_node(db).identifier() {
                Some(identifier) => SyntaxElement::Token(identifier),
                None => node_element(&method_call, db),
            };
            self.check_not_calling_drop(resolved, element);
        }
    }

    pub(super) fn check_yield_expr(&mut self, expr: &PsiNode<RsYieldExpr>) {
        let Some(yield_) = expr.syntax_node(self.db).yield_() else {
            return;
        };
        let generators = CompilerFeature::generators();
        let feature = if generators.availability(self.db, expr) == FeatureAvailability::Removed {
            CompilerFeature::coroutines()
        } else {
            generators
        };
        self.check_feature(
            feature,
            SyntaxElement::Token(yield_),
            &RsBundle::message("yield.syntax", &[]),
        );
    }

    /// E0040: Explicit destructor call (call to `Drop::drop()` method on an instance explicitly)
    fn check_not_calling_drop(&mut self, resolved: Option<AnyRsElement>, element: SyntaxElement) {
        let db = self.db;
        let Some(function) = resolved.and_then(|it| it.cast::<PsiNode<RsFunction>>()) else {
            return;
        };
        if function.name(db).as_deref() != Some("drop") {
            return;
        }
        let trait_ = match function.owner(db) {
            // core::ops::drop::Drop::drop(x)
            RsAbstractableOwner::Trait(trait_) => Some(trait_),
            // Foo::drop(x), x.drop()
            RsAbstractableOwner::Impl { impl_, .. } => {
                impl_.trait_ref(db).and_then(|it| it.resolve_to_trait(db))
            }
            RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => None,
        };
        let Some(trait_) = trait_ else {
            return;
        };
        if trait_.known_items(db).drop(db).as_ref() == Some(&trait_) {
            self.add(RsDiagnostic::new(
                element_key(&element),
                RsDiagnosticKind::ExplicitCallToDrop,
            ));
        }
    }

    pub(super) fn check_struct_literal_field(&mut self, field: &PsiNode<RsStructLiteralField>) {
        self.check_reference_is_public(field, field);
    }

    pub(super) fn check_unary(&mut self, o: &PsiNode<RsUnaryExpr>) {
        let db = self.db;
        if let Some(box_) = o.syntax_node(db).box_() {
            let fix = ide_fix(ReplaceBoxSyntaxFix::new(o.clone()));
            self.check_feature_with_fixes(
                CompilerFeature::box_syntax(),
                SyntaxElement::Token(box_),
                &RsBundle::message("box.expression.syntax", &[]),
                Vec::new(),
                vec![fix],
            );
        }

        if let Some(raw) = o.raw(db) {
            self.check_feature(
                CompilerFeature::raw_ref_op(),
                SyntaxElement::Token(raw),
                &RsBundle::message("raw.address.of.syntax", &[]),
            );
        }

        self.check_reference_to_static_mut(o);
    }

    /// `&STATIC_MUT` and `&mut STATIC_MUT` are denied since edition 2024 (`static_mut_refs`);
    /// `&raw const STATIC_MUT` and `&raw mut STATIC_MUT` are the way to go.
    fn check_reference_to_static_mut(&mut self, o: &PsiNode<RsUnaryExpr>) {
        let db = self.db;
        let (message, replacement) = match o.operator_type(db) {
            UnaryOperator::Ref => (
                "inspection.message.shared.reference.to.mutable.static",
                "&raw const ",
            ),
            UnaryOperator::RefMut => (
                "inspection.message.mutable.reference.to.mutable.static",
                "&raw mut ",
            ),
            _ => return,
        };
        let Some(mut operand) = o.expr(db) else {
            return;
        };
        while let Some(inner) = operand.cast::<RsParenExpr>().and_then(|it| it.expr(db)) {
            operand = inner;
        }
        let is_static_mut = operand
            .cast::<RsPathExpr>()
            .and_then(|it| it.path(db))
            .and_then(|path| path.reference(db))
            .and_then(|it| it.resolve(db))
            .and_then(|it| it.cast::<PsiNode<RsConstant>>())
            .is_some_and(|constant| constant.constant_kind(db) == RsConstantKind::MutStatic);
        if !is_static_mut || !o.is_at_least_edition_2024(db) {
            return;
        }

        let mut fixes: Vec<Box<dyn LocalQuickFix>> = Vec::new();
        let operator_range = TextRange::new(o.text_range().start(), operand.text_range().start());
        if self
            .holder
            .current_annotation_session()
            .is_in_annotated_tree(o)
            && let Some(fix) = o.containing_file(db).and_then(|file| {
                SubstituteTextFix::replace(
                    db,
                    RsBundle::message("intention.name.replace.with2", &[&replacement.trim_end()]),
                    &file,
                    operator_range,
                    replacement.to_owned(),
                )
            })
        {
            fixes.push(boxed(fix));
        }
        self.create_error_annotation(
            &SyntaxElement::Node(o.syntax(db)),
            RsBundle::message(message, &[]),
            fixes,
        );
    }

    pub(super) fn check_binary(&mut self, o: &PsiNode<RsBinaryExpr>) {
        let db = self.db;
        let Some(expr) = o.cast::<RsExpr>() else {
            return;
        };
        if is_comparison_binary_expr(db, Some(&expr))
            && (is_comparison_binary_expr(db, o.left(db).as_ref())
                || is_comparison_binary_expr(db, o.right(db).as_ref()))
        {
            let fixes = AddTurbofishFix::for_binary(db, o)
                .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
                .into_iter()
                .collect();
            self.create_error_annotation(
                &node_element(o, db),
                RsBundle::message(
                    "inspection.message.chained.comparison.operator.require.parentheses",
                    &[],
                ),
                fixes,
            );
        }
    }

    pub(super) fn check_condition(&mut self, element: &PsiNode<RsCondition>) {
        let db = self.db;
        let Some(RsExpr::LetExpr(let_expr)) = element.syntax_node(db).expr() else {
            return;
        };
        let Some(RsPat::OrPat(or_pat)) = let_expr.pat() else {
            return;
        };
        let pats: Vec<RsPat> = or_pat.pat_list().collect();
        let (Some(first), Some(last)) = (pats.first(), pats.last()) else {
            return;
        };
        self.check_feature_range(
            CompilerFeature::if_while_or_patterns(),
            SyntaxElement::Node(first.syntax().clone()),
            Some(SyntaxElement::Node(last.syntax().clone())),
            RsBundle::message(
                "inspection.message.multiple.patterns.in.if.let.while.let.are.unstable",
                &[],
            ),
            Vec::new(),
        );
    }

    pub(super) fn check_let_expr(&mut self, element: &PsiNode<RsLetExpr>) {
        let db = self.db;
        let parent = element.parent(db);
        if !is_kind(parent.as_ref(), SyntaxKind::CONDITION)
            && !is_kind(parent.as_ref(), SyntaxKind::MATCH_ARM_GUARD)
        {
            let let_chains = if is_let_chain_operand(element.syntax(db))
                && element.is_at_least_edition_2024(db)
            {
                CompilerFeature::let_chains_edition_2024()
            } else {
                CompilerFeature::let_chains()
            };
            self.check_feature_range(
                let_chains,
                node_element(element, db),
                None,
                RsBundle::message(
                    "inspection.message.let.expressions.in.this.position.are.unstable",
                    &[],
                ),
                Vec::new(),
            );
        }

        if let Some(pat) = element.syntax_node(db).pat().map(PsiNode::new)
            && pat.is_irrefutable(db)
        {
            self.check_feature(
                CompilerFeature::irrefutable_let_patterns(),
                node_element(&pat, db),
                &RsBundle::message("irrefutable.let.pattern", &[]),
            );
        }
    }

    pub(super) fn check_constant(&mut self, element: &PsiNode<RsConstant>) {
        if let Some(owner) = AnyRsInferenceContextOwner::from_psi_node(element.upcast()) {
            self.collect_diagnostics(&owner);
        }
        self.check_duplicates_in_context(element);
    }

    pub(super) fn collect_diagnostics(&mut self, element: &AnyRsInferenceContextOwner) {
        let inference = self_inference_result(self.db, element);
        for diagnostic in &inference.diagnostics {
            if diagnostic.inspection_class() == RsDiagnosticInspectionClass::RsErrorAnnotator {
                self.add(diagnostic.clone());
            }
        }
    }

    pub(super) fn check_block_expr(&mut self, expr: &PsiNode<RsBlockExpr>) {
        let db = self.db;
        let node = expr.syntax_node(db);
        if let Some(label) = node.label_decl() {
            self.check_feature(
                CompilerFeature::label_break_value(),
                SyntaxElement::Node(label.syntax().clone()),
                &RsBundle::message("label.on.block", &[]),
            );
        }

        if let Some(const_) = node.const_() {
            let in_pattern = expr
                .parent(db)
                .is_some_and(|it| RsPat::can_cast(it.raw_kind()));
            if in_pattern {
                self.check_feature(
                    CompilerFeature::inline_const_pat(),
                    SyntaxElement::Token(const_),
                    &RsBundle::message("inline.const.pat", &[]),
                );
            } else {
                self.check_feature(
                    CompilerFeature::inline_const(),
                    SyntaxElement::Token(const_),
                    &RsBundle::message("inline.const", &[]),
                );
            }
        }
    }

    /// E0586: inclusive range with no end
    pub(super) fn check_range_expr(&mut self, range: &PsiNode<RsRangeExpr>) {
        let db = self.db;
        let node = range.syntax_node(db);
        if let Some(dotdotdot) = node.dotdotdot() {
            // rustc has no error code for this ("error: unexpected token: `...`")
            self.create_error_annotation(
                &SyntaxElement::Token(dotdotdot),
                RsBundle::message(
                    "inspection.message.syntax.deprecated.use.for.exclusive.range.or.for.inclusive.range",
                    &[],
                ),
                Vec::new(),
            );
            return;
        }
        let Some(op) = node.dotdoteq() else {
            return;
        };
        if range.end(db).is_none() {
            self.add(RsDiagnostic::new(
                token_key(&op),
                RsDiagnosticKind::InclusiveRangeWithNoEndError,
            ));
        }
    }

    pub(super) fn check_lit_expr(&mut self, expr: &PsiNode<RsLitExpr>) {
        let db = self.db;
        let kind = expr
            .syntax(db)
            .children_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .find_map(|token| RsLiteralKind::from_syntax_token(&token));
        if let Some(RsLiteralKind {
            kind: RsLiteralKindKind::String { is_c_str: true, .. },
            ..
        }) = kind
        {
            self.check_feature(
                CompilerFeature::c_str_literal(),
                node_element(expr, db),
                &RsBundle::message("c.str.literals", &[]),
            );
        }
    }

    pub(super) fn check_lambda_expr(&mut self, expr: &PsiNode<RsLambdaExpr>) {
        let Some(const_) = expr.syntax_node(self.db).const_() else {
            return;
        };
        self.check_feature(
            CompilerFeature::const_closures(),
            SyntaxElement::Token(const_),
            &RsBundle::message("const.closures", &[]),
        );
    }

    pub(super) fn check_array_expr(&mut self, o: &PsiNode<RsArrayExpr>) {
        if let Some(size_expr) = o.size_expr(self.db) {
            self.check_array_size_expr(&size_expr);
        }
    }

    pub(super) fn check_array_size_expr(&mut self, size_expr: &PsiNode<RsExpr>) {
        let db = self.db;
        for path_expr in size_expr.descendants_of_type_or_self::<PsiNode<RsPathExpr>>(db) {
            let Some(resolved) = path_expr
                .path(db)
                .and_then(|it| it.reference(db))
                .and_then(|it| it.resolve(db))
            else {
                continue;
            };
            let is_const = match resolved.kind() {
                SyntaxKind::CONSTANT | SyntaxKind::CONST_PARAMETER => true,
                SyntaxKind::FUNCTION => resolved
                    .cast::<PsiNode<RsFunction>>()
                    .is_some_and(|it| it.is_const(db)),
                _ => false,
            };
            if is_const {
                continue;
            }
            let kind = if resolved.kind() == SyntaxKind::PAT_BINDING {
                RsDiagnosticKind::NonConstantValueInConstantError
            } else {
                RsDiagnosticKind::NonConstantCallInConstantError
            };
            self.add(RsDiagnostic::new(path_expr.node_key(), kind));
        }
    }

    pub(super) fn check_field_lookup(&mut self, field: &PsiNode<RsFieldLookup>) {
        if field.is_async(self.db) {
            self.check_is_async_context(field);
        }
    }
}

/// Whether `let_expr` is an operand of a `&&` chain forming an `if` or `while` condition.
fn is_let_chain_operand(let_expr: SyntaxNode) -> bool {
    let mut node = let_expr;
    while let Some(parent) = node.parent() {
        if parent.kind() == SyntaxKind::CONDITION.raw() {
            return true;
        }
        let is_and = RsBinaryExpr::cast(parent.clone())
            .and_then(|it| it.binary_op())
            .is_some_and(|op| op.andand().is_some());
        if !is_and {
            return false;
        }
        node = parent;
    }
    false
}

fn is_comparison_binary_expr(db: &RoverDb, expr: Option<&PsiNode<RsExpr>>) -> bool {
    let Some(binary) = expr.and_then(|it| it.cast::<RsBinaryExpr>()) else {
        return false;
    };
    matches!(
        binary.operator_type(db),
        BinaryOperator::Bool(BoolOp::Comparison(_) | BoolOp::Equality(_))
    )
}
