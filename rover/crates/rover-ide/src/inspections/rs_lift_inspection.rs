//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsLiftInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::openapiext::Testmark;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsMatchArm};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::HighlightSeverity;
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
        todo!()
    }
}

impl Visitor<'_, '_> {
    fn check_expr(&mut self, db: &RoverDb, e: &PsiNode<RsExpr>, keyword: &SyntaxToken) {
        todo!()
    }
}

/// Reports `expr` on its `keyword` (`if` or `match`).
fn register(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    expr: &PsiNode<RsExpr>,
    keyword: &SyntaxToken,
) {
    todo!()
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
        todo!()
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
        todo!()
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
    todo!()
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
    todo!()
}

/// Collects the `return`s ending every branch of `element` into `result`; `false` if some
/// branch doesn't end with one.
fn collect_foldable_returns(
    db: &RoverDb,
    element: &AnyRsElement,
    result: &mut Vec<FoldableElement>,
) -> bool {
    todo!()
}
