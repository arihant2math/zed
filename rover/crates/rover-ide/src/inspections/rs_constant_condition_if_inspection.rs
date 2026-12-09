//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsConstantConditionIfInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsBlockExpr, RsCondition, RsIfExpr};
use rover_syntax::red::SyntaxElement;
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects `if` expressions with a condition that is always `true` or always `false`.
///
/// See also [`RsRedundantElseInspection`](crate::inspections::RsRedundantElseInspection).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsConstantConditionIfInspection;

impl RsConstantConditionIfInspection {
    /// Deletes the `if` expression, together with the `else` of the enclosing `if` when it is
    /// part of an `else if` cascade.
    fn create_delete_else_branch_fix(
        &self,
        db: &RoverDb,
        if_expr: &PsiNode<RsIfExpr>,
        is_inside_cascade_if: bool,
    ) -> Box<dyn LocalQuickFix> {
        todo!()
    }
}

impl RsLocalInspectionTool for RsConstantConditionIfInspection {
    fn short_name(&self) -> &'static str {
        "RsConstantConditionIf"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.constant.condition.if.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            inspection: self,
            holder,
        }
        .visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    inspection: &'a RsConstantConditionIfInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}

/// Replaces the `if` expression with the branch selected by the constant condition.
struct SimplifyFix {
    element: PsiNode<RsCondition>,
    condition_value: bool,
}

impl LocalQuickFix for SimplifyFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.simplify.expression", &[])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

fn is_used_as_expression(db: &RoverDb, if_expr: &PsiNode<RsIfExpr>) -> bool {
    todo!()
}

/// Replaces `if_expr` with the contents of `branch`. Returns the element replacing the
/// expression, `None` if the expression was a statement whose statements were spliced into
/// the enclosing block.
fn replace_with_block_content(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    if_expr: &PsiNode<RsIfExpr>,
    branch: &PsiNode<RsBlock>,
) -> Option<SyntaxElement> {
    todo!()
}

/// Whether the `if` expression is the `else if` of another `if` expression.
fn is_inside_cascade_if(db: &RoverDb, if_expr: &PsiNode<RsIfExpr>) -> bool {
    todo!()
}

fn wrap_as_block_expr(
    db: &RoverDb,
    block: &PsiNode<RsBlock>,
    factory: &RsPsiFactory,
) -> RsBlockExpr {
    todo!()
}
