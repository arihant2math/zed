//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsAssertEqualInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_core::macros::macro_expansion::MacroExpansionRsMacroCallExt;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsExprRsBinaryExprExt, RsMacroCallExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ImplLookup;
use rover_core::types::consts::const_::{BinaryOperator, BoolOp, EqualityOp};
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsAssertMacroArgument, RsBinaryExpr, RsExpr, RsMacroCall};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::fixes::add_remaining_arms_fix::apply_and_reformat;
use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Suggests replacing `assert!(a == b)` with `assert_eq!(a, b)` (and `assert!(a != b)` with
/// `assert_ne!(a, b)`).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsAssertEqualInspection;

impl RsLocalInspectionTool for RsAssertEqualInspection {
    fn short_name(&self) -> &'static str {
        "RsAssertEqual"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.assert.equal.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

pub struct RsAssertEqualInspectionTestmarks;

impl RsAssertEqualInspectionTestmarks {
    pub const PARTIAL_EQ_TRAIT_IS_NOT_IMPLEMENTED: Testmark =
        Testmark::new("PartialEqTraitIsNotImplemented");
    pub const DEBUG_TRAIT_IS_NOT_IMPLEMENTED: Testmark =
        Testmark::new("DebugTraitIsNotImplemented");
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(call) = element
            .as_node()
            .and_then(|node| RsMacroCall::cast(node.clone()))
        else {
            return;
        };
        let call = PsiNode::new(call);
        if call.macro_name(db) != "assert" {
            return;
        }
        let Some(expr) = call
            .syntax_node(db)
            .assert_macro_argument()
            .and_then(|argument| argument.expr())
            .and_then(|expr| RsBinaryExpr::cast(expr.syntax().clone()))
            .map(PsiNode::new)
        else {
            return;
        };
        if expr.binary_op(db).is_none() {
            return;
        }

        let (macro_name, operator) = match expr.operator_type(db) {
            BinaryOperator::Bool(BoolOp::Equality(EqualityOp::Eq)) => ("assert_eq", "=="),
            BinaryOperator::Bool(BoolOp::Equality(EqualityOp::Excleq)) => ("assert_ne", "!="),
            _ => return,
        };

        if !is_expr_suitable(db, &expr) {
            return;
        }

        self.holder.register_problem(
            db,
            &call,
            RsBundle::message(
                "inspection.message.assert.b.can.be.b",
                &[&operator, &macro_name],
            ),
            vec![Box::new(SpecializedAssertQuickFix {
                element: call.clone(),
                assert_name: macro_name,
            })],
        );
    }
}

/// Whether both operands implement `Debug` (required by `assert_eq!`) and can be compared.
fn is_expr_suitable(db: &RoverDb, expr: &PsiNode<RsBinaryExpr>) -> bool {
    let Some(left) = expr.left(db) else {
        return false;
    };
    let Some(right) = expr.right(db) else {
        return false;
    };
    let left_type = left.type_(db);
    let right_type = right.type_(db);

    let lookup = ImplLookup::relative_to(db, expr);
    // The `assert_eq!` macro, as opposed to `assert!`, requires both arguments to implement `core::fmt::Debug`.
    if !lookup.is_debug(&left_type).is_true() || !lookup.is_debug(&right_type).is_true() {
        RsAssertEqualInspectionTestmarks::DEBUG_TRAIT_IS_NOT_IMPLEMENTED.hit();
        return false;
    }
    // Don't try to convert `assert!` macro into `assert_eq!/assert_ne!`
    // if expressions can't be compared at all
    if !lookup.is_partial_eq(&left_type, &right_type).is_true() {
        RsAssertEqualInspectionTestmarks::PARTIAL_EQ_TRAIT_IS_NOT_IMPLEMENTED.hit();
        return false;
    }
    true
}

/// Replaces `assert!` with `assert_eq!` or `assert_ne!`.
struct SpecializedAssertQuickFix {
    element: PsiNode<RsMacroCall>,
    assert_name: &'static str,
}

impl SpecializedAssertQuickFix {
    fn compared_assert_args(
        &self,
        db: &RoverDb,
        arg: &PsiNode<RsAssertMacroArgument>,
    ) -> Option<(PsiNode<RsExpr>, PsiNode<RsExpr>)> {
        let expr = RsBinaryExpr::cast(arg.try_syntax_node(db)?.expr()?.syntax().clone())
            .map(PsiNode::new)?;
        let right = expr.right(db)?;
        Some((expr.left(db)?, right))
    }
}

impl LocalQuickFix for SpecializedAssertQuickFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.convert.to.macro", &[&self.assert_name])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let db = ctx.db;
        let Some(call) = self.element.try_syntax_node(db) else {
            return;
        };
        let Some(assert_arg) = call.assert_macro_argument() else {
            return;
        };
        let assert_arg = PsiNode::new(assert_arg);
        let Some((left, right)) = self.compared_assert_args(db, &assert_arg) else {
            return;
        };
        let format_args: Vec<String> = assert_arg
            .try_syntax_node(db)
            .map(|arg| {
                arg.format_macro_arg_list()
                    .map(|it| it.syntax().text())
                    .collect()
            })
            .unwrap_or_default();
        let appendix = if format_args.is_empty() {
            String::new()
        } else {
            format!(",{}", format_args.join(", "))
        };
        let Some(braces) = self.element.braces_kind(db) else {
            return;
        };
        let new_assert = RsPsiFactory::new().create_macro_call(
            self.element.expansion_context(db),
            braces,
            self.assert_name,
            &format!("{}, {}{appendix}", left.text(db), right.text(db)),
        );
        let mut editor = SyntaxEditor::new(
            call.syntax()
                .parent()
                .unwrap_or_else(|| call.syntax().clone()),
        );
        editor.replace(call.syntax().clone(), new_assert.syntax().clone());
        if let Err(error) = apply_and_reformat(ctx, editor) {
            tracing::error!("cannot convert to `{}`: {error}", self.assert_name);
        }
    }

    fn supports_macros(&self) -> bool {
        true
    }
}
