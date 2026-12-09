//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsRedundantElseInspection.kt

use std::iter;

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::{PsiElementExt, RsLetExprExt, RsPatExt};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsCondition, RsElseBranch, RsExpr, RsIfExpr, RsLetDecl, RsLetElseBranch,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::framework::action::LocalQuickFix;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects redundant `else` statements preceded by an irrefutable pattern.
///
/// Quick fix: Remove `else`
///
/// See also [`RsConstantConditionIfInspection`](crate::inspections::RsConstantConditionIfInspection).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsRedundantElseInspection;

impl RsLocalInspectionTool for RsRedundantElseInspection {
    fn short_name(&self) -> &'static str {
        "RsRedundantElse"
    }

    fn display_name(&self) -> String {
        RsBundle::message("redundant.else", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(node) = element.as_node() else {
            return;
        };
        if let Some(branch) = RsElseBranch::cast(node.clone()) {
            let Some(else_) = branch.else_() else {
                return;
            };
            let range = else_.text_range() - node.text_range().start();
            let branch = PsiNode::new(branch);
            if is_redundant_rs_else_branch(db, &branch)
                && let Some(expr) = AnyRsElement::from_psi_node(branch.upcast())
            {
                self.register_problem(db, &expr, range);
            }
        } else if let Some(branch) = RsLetElseBranch::cast(node.clone()) {
            let Some(else_) = branch.else_() else {
                return;
            };
            let range = else_.text_range() - node.text_range().start();
            let branch = PsiNode::new(branch);
            if CompilerFeature::let_else().availability(db, &branch)
                != FeatureAvailability::Available
            {
                return;
            }
            if is_redundant_rs_let_else_branch(db, &branch)
                && let Some(expr) = AnyRsElement::from_psi_node(branch.upcast())
            {
                self.register_problem(db, &expr, range);
            }
        }
    }
}

impl Visitor<'_, '_> {
    /// Reports the `else` at `text_range` of `expr`, offering to remove `expr`.
    fn register_problem(&mut self, db: &RoverDb, expr: &AnyRsElement, text_range: TextRange) {
        let Some(file) = expr.containing_file(db) else {
            return;
        };
        let fixes = SubstituteTextFix::delete(
            db,
            RsBundle::message("intention.name.remove.else", &[]),
            &file,
            expr.range_with_prev_space(db),
        )
        .into_iter()
        .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
        .collect();
        self.holder.register_problem_with_range_in_element(
            db,
            expr,
            text_range,
            RsBundle::message("inspection.message.redundant.else", &[]),
            fixes,
            false,
        );
    }
}

/// Whether a condition of the `if` expression the branch belongs to, or of an enclosing `if`
/// of the same `else if` cascade, is an irrefutable `let`.
fn is_redundant_rs_else_branch(db: &RoverDb, else_branch: &PsiNode<RsElseBranch>) -> bool {
    let mut candidate = Some(else_branch.syntax(db));
    while let Some(node) =
        candidate.filter(|it| RsElseBranch::can_cast(it.kind()) || RsIfExpr::can_cast(it.kind()))
    {
        let conditions = iter::successors(node.prev_sibling(), SyntaxNode::prev_sibling)
            .filter_map(RsCondition::cast);
        for condition in conditions {
            if is_redundant_rs_condition(db, &PsiNode::new(condition)) {
                return true;
            }
        }
        candidate = node.parent();
    }
    false
}

/// Whether the pattern of the `let` declaration is irrefutable.
fn is_redundant_rs_let_else_branch(db: &RoverDb, else_branch: &PsiNode<RsLetElseBranch>) -> bool {
    else_branch
        .parent(db)
        .and_then(|parent| parent.cast::<RsLetDecl>())
        .and_then(|decl| decl.syntax_node(db).pat())
        .is_some_and(|pat| PsiNode::new(pat).is_irrefutable(db))
}

/// Whether the condition is a `let` with only irrefutable patterns.
#[allow(deprecated)]
fn is_redundant_rs_condition(db: &RoverDb, condition: &PsiNode<RsCondition>) -> bool {
    let Some(RsExpr::LetExpr(let_expr)) = condition.syntax_node(db).expr() else {
        return false;
    };
    PsiNode::new(let_expr)
        .pat_list(db)
        .is_some_and(|pats| pats.iter().all(|pat| pat.is_irrefutable(db)))
}
