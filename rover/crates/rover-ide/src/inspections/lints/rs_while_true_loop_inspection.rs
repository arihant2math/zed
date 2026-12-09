//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsWhileTrueLoopInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsWhileExpr};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};
use crate::utils::expr_utils::ExprUtilsRsConditionExt as _;

/// Reports `while true` loops that should be written as `loop` (`while_true`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsWhileTrueLoopInspection;

impl RsWhileTrueLoopInspection {
    fn visit_while_expr(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsWhileExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let while_expr = o.syntax_node(db);
        let Some(condition) = while_expr.condition().map(PsiNode::new) else {
            return;
        };
        let Some(expr) = condition.skip_paren_expr_down(db) else {
            return;
        };
        let RsExpr::LitExpr(literal) = expr.syntax_node(db) else {
            return;
        };
        if while_expr.block().is_none() {
            return;
        }
        let Some(while_token) = while_expr.while_() else {
            return;
        };
        if literal.syntax().text().to_string() != "true" {
            return;
        }
        let start = while_token.text_range().start() - while_expr.syntax().text_range().start();
        let end = condition.text_range().end() - while_expr.syntax().text_range().start();
        self.register_lint_problem_with_range_in_element(
            db,
            holder,
            o,
            RsBundle::message("inspection.message.denote.infinite.loops.with.loop", &[]),
            TextRange::new(start, end),
            RsLintHighlightingType::WEAK_WARNING,
            vec![Box::new(UseLoopFix { element: o.clone() })],
        );
    }
}

impl RsLocalInspectionTool for RsWhileTrueLoopInspection {
    fn short_name(&self) -> &'static str {
        "RsWhileTrueLoop"
    }

    fn display_name(&self) -> String {
        RsBundle::message("while.true.loop", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(while_expr) = node_of::<RsWhileExpr>(element) {
            self.visit_while_expr(db, &while_expr, holder);
        }
    }
}

impl RsLintInspection for RsWhileTrueLoopInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::WhileTrue)
    }
}

/// Replaces `'label: while true { .. }` with `'label: loop { .. }`.
struct UseLoopFix {
    element: PsiNode<RsWhileExpr>,
}

impl LocalQuickFix for UseLoopFix {
    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.use.loop", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let Some(element) = self.element.try_syntax_node(ctx.db) else {
            return;
        };
        let Some(block) = element.block() else {
            return;
        };
        let label = element
            .label_decl()
            .map(|label| format!("{} ", label.syntax().text()))
            .unwrap_or_default();
        let text = format!("{label}loop {}", block.syntax().text());
        let loop_expr = RsPsiFactory::new().create_expression(&text);
        let node = element.syntax().clone();
        let mut editor = SyntaxEditor::new(node.clone());
        editor.replace(node, loop_expr.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot replace `while true` with `loop`: {error}");
        }
    }

    fn supports_macros(&self) -> bool {
        true
    }
}
