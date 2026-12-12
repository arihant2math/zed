//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsLiftInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::{RsMatchExprExt, RsStmtRsExprStmtExt};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsBlockExpr, RsExpr, RsExprStmt, RsIfExpr, RsMatchArm, RsMatchExpr, RsRetExpr, RsStmt,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, shift_into_element};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects `if` and `match` expressions whose every branch ends with `return`, suggesting to
/// lift the `return` out of the expression.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsLiftInspection;

impl RsLocalInspectionTool for RsLiftInspection {
    fn short_name(&self) -> &'static str {
        "RsLift"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.lift.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn is_syntax_only(&self) -> bool {
        true
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor { holder }.visit(db, element);
    }
}

pub struct RsLiftInspectionTestmarks;

impl RsLiftInspectionTestmarks {
    pub const INSIDE_RET_EXPR: Testmark = Testmark::new("InsideRetExpr");
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        let Some(node) = element.as_node() else {
            return;
        };
        let keyword = if let Some(if_expr) = RsIfExpr::cast(node.clone()) {
            if node
                .parent()
                .is_some_and(|parent| parent.kind() == SyntaxKind::ELSE_BRANCH.raw())
            {
                return;
            }
            if_expr.if_()
        } else if let Some(match_expr) = RsMatchExpr::cast(node.clone()) {
            match_expr.match_()
        } else {
            return;
        };
        let Some(keyword) = keyword else {
            return;
        };
        let expr = PsiNode::new(RsNode::from(node.clone()));
        if let Some(expr) = expr.cast::<RsExpr>() {
            self.check_expr(db, &expr, &keyword);
        }
    }
}

impl Visitor<'_, '_> {
    fn check_expr(&mut self, db: &RoverDb, e: &PsiNode<RsExpr>, keyword: &SyntaxToken) {
        if has_foldable_returns(db, e) {
            register(db, self.holder, e, keyword);
        }
    }
}

/// Reports `expr` on its `keyword` (`if` or `match`).
fn register(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    expr: &PsiNode<RsExpr>,
    keyword: &SyntaxToken,
) {
    let keyword_name = keyword.text().to_owned();
    let Some(range) = shift_into_element(keyword.text_range(), expr) else {
        return;
    };
    holder.register_problem_with_range_in_element(
        db,
        expr,
        range,
        RsBundle::message(
            "inspection.message.return.can.be.lifted.out",
            &[&keyword_name],
        ),
        vec![Box::new(LiftReturnOutFix {
            element: expr.clone(),
            keyword: keyword_name,
        })],
        false,
    );
}

/// Replaces the `return`s ending the branches of the expression with their values and puts a
/// single `return` before the expression.
struct LiftReturnOutFix {
    element: PsiNode<RsExpr>,
    keyword: String,
}

impl LiftReturnOutFix {
    /// Adds a comma after the arm if it is not the last arm of its `match`.
    fn add_comma_if_needed(
        &self,
        db: &RoverDb,
        editor: &mut SyntaxEditor,
        arm: &PsiNode<RsMatchArm>,
        psi_factory: &RsPsiFactory,
    ) {
        let Some(arm_node) = arm.try_syntax_node(db) else {
            return;
        };
        if arm_node.comma().is_some() {
            return;
        }
        let Some(arms) = arm
            .ancestor_strict::<PsiNode<RsMatchExpr>>(db)
            .map(|match_expr| match_expr.arms(db))
        else {
            return;
        };
        let Some(index) = arms.iter().position(|it| it == arm) else {
            return;
        };
        if index == arms.len() - 1 {
            return;
        }
        editor.append_child(arm_node.syntax(), psi_factory.create_comma());
    }
}

impl LocalQuickFix for LiftReturnOutFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.lift.return.out", &[&self.keyword])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.lift.return", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let db = ctx.db;
        let Some(foldable_returns) = get_foldable_returns(db, &self.element) else {
            return;
        };
        let Some(node) = self.element.try_syntax(db) else {
            return;
        };
        let factory = RsPsiFactory::new();
        let mut replacements = Vec::with_capacity(foldable_returns.len());
        for foldable in &foldable_returns {
            let text = foldable.expr.text(db);
            let Some(expr) = factory.try_create_expression(&text) else {
                tracing::warn!("cannot create an expression from `{text}`");
                return;
            };
            replacements.push(expr);
        }
        let replace_returns = |editor: &mut SyntaxEditor| {
            for (foldable, expr) in foldable_returns.iter().zip(&replacements) {
                replace_with_tail_expr(db, editor, &foldable.element_to_replace, expr);
            }
        };

        let mut editor = SyntaxEditor::new(node.clone());
        let parent = self.element.parent(db);
        if parent
            .as_ref()
            .is_some_and(|parent| parent.kind() == SyntaxKind::RET_EXPR)
        {
            RsLiftInspectionTestmarks::INSIDE_RET_EXPR.hit();
            replace_returns(&mut editor);
        } else {
            let mut scratch = SyntaxEditor::new(node.clone());
            replace_returns(&mut scratch);
            let lifted = match scratch.finish() {
                Ok(edit) => edit
                    .text_edit
                    .apply_to_range(node.text_range())
                    .map(|range| edit.new_root.covering_element(range).text()),
                Err(error) => {
                    tracing::error!("cannot lift `return` out of `{}`: {error}", self.keyword);
                    None
                }
            };
            let Some(lifted) = lifted else {
                return;
            };
            if let Some(arm) = parent.and_then(|parent| parent.cast::<RsMatchArm>()) {
                self.add_comma_if_needed(db, &mut editor, &arm, &factory);
            }
            editor.replace(node, factory.create_ret_expr(&lifted).syntax().clone());
        }
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot lift `return` out of `{}`: {error}", self.keyword);
        }
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Replaces `element` (a `return` expression or statement) with `expr` as a tail expression.
fn replace_with_tail_expr(
    db: &RoverDb,
    editor: &mut SyntaxEditor,
    element: &AnyRsElement,
    expr: &RsExpr,
) {
    let node = element.syntax(db);
    if RsExpr::can_cast(node.kind()) {
        editor.replace(node, expr.syntax().clone());
    } else if RsStmt::can_cast(node.kind()) {
        let new_stmt = RsPsiFactory::new()
            .try_create_expr_stmt_without_semicolon("()")
            .expect("invariant: `()` is an expression statement");
        let unit = new_stmt
            .expr()
            .expect("invariant: an expression statement has an expression");
        editor.replace(unit.syntax().clone(), expr.syntax().clone());
        editor.replace(node, new_stmt.syntax().clone());
    }
}

/// A value returned from a branch: `expr` of the `return` expression or statement
/// `element_to_replace`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct FoldableElement {
    expr: PsiNode<RsExpr>,
    element_to_replace: AnyRsElement,
}

fn has_foldable_returns(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    get_foldable_returns(db, expr).is_some()
}

/// The `return`s ending every branch of `expr`; `None` if some branch doesn't end with one.
fn get_foldable_returns(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Option<Vec<FoldableElement>> {
    let element = AnyRsElement::from_psi_node(expr.psi())?;
    let mut result = Vec::new();
    collect_foldable_returns(db, &element, &mut result).then_some(result)
}

fn any_element(node: &impl AstNode) -> Option<AnyRsElement> {
    AnyRsElement::from_psi_node(PsiNode::new(RsNode::from(node.syntax().clone())))
}

fn collect_foldable_returns_of(
    db: &RoverDb,
    node: Option<SyntaxNode>,
    result: &mut Vec<FoldableElement>,
) -> bool {
    node.and_then(|node| any_element(&RsNode::from(node)))
        .is_some_and(|element| collect_foldable_returns(db, &element, result))
}

/// Collects the `return`s ending every branch of `element` into `result`; `false` if some
/// branch doesn't end with one.
fn collect_foldable_returns(
    db: &RoverDb,
    element: &AnyRsElement,
    result: &mut Vec<FoldableElement>,
) -> bool {
    let node = element.syntax(db);
    let foldable = |expr: RsExpr| FoldableElement {
        expr: PsiNode::new(expr),
        element_to_replace: element.clone(),
    };
    if let Some(ret) = RsRetExpr::cast(node.clone()) {
        let Some(expr) = ret.expr() else {
            return false;
        };
        result.push(foldable(expr));
    } else if let Some(stmt) = RsExprStmt::cast(node.clone()) {
        let has_semicolon = element
            .cast::<PsiNode<RsExprStmt>>()
            .is_some_and(|stmt| stmt.has_semicolon(db));
        if has_semicolon {
            let Some(RsExpr::RetExpr(ret)) = stmt.expr() else {
                return false;
            };
            let Some(expr) = ret.expr() else {
                return false;
            };
            result.push(foldable(expr));
        } else if !collect_foldable_returns_of(db, stmt.expr().map(|e| e.syntax().clone()), result)
        {
            return false;
        }
    } else if RsBlock::can_cast(node.kind()) {
        if !collect_foldable_returns_of(db, node.last_child(), result) {
            return false;
        }
    } else if let Some(block_expr) = RsBlockExpr::cast(node.clone()) {
        let block = block_expr.block().map(|b| b.syntax().clone());
        if !collect_foldable_returns_of(db, block, result) {
            return false;
        }
    } else if let Some(if_expr) = RsIfExpr::cast(node.clone()) {
        let block = if_expr.block().map(|b| b.syntax().clone());
        if !collect_foldable_returns_of(db, block, result) {
            return false;
        }
        let Some(else_branch) = if_expr.else_branch() else {
            return false;
        };
        let branch = match else_branch.if_expr() {
            Some(else_if) => Some(else_if.syntax().clone()),
            None => else_branch.block().map(|b| b.syntax().clone()),
        };
        if !collect_foldable_returns_of(db, branch, result) {
            return false;
        }
    } else if let Some(match_expr) = RsMatchExpr::cast(node) {
        let Some(body) = match_expr.match_body() else {
            return false;
        };
        let mut arms = body.match_arm_list().peekable();
        if arms.peek().is_none() {
            return false;
        }
        for arm in arms {
            let expr = arm.expr().map(|e| e.syntax().clone());
            if !collect_foldable_returns_of(db, expr, result) {
                return false;
            }
        }
    } else {
        return false;
    }
    true
}
