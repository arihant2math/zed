//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnusedMustUseInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsItemElement, PsiNode, RsNode};
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsExprStmt, RsFunction};
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

fn returns_std_result(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}

/// Binds the unused value to `_`: `let _ = expr;`.
struct FixAddLetUnderscore {
    anchor: PsiNode<RsExpr>,
}

impl LocalQuickFix for FixAddLetUnderscore {
    fn family_name(&self) -> String {
        RsBundle::message("inspection.UnusedMustUse.FixAddLetUnderscore.name", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Awaits the unused future: `expr.await`.
struct AddAwaitFix {
    element: PsiNode<RsExpr>,
}

impl LocalQuickFix for AddAwaitFix {
    fn family_name(&self) -> String {
        RsBundle::message("inspection.UnusedMustUse.AddAwaitFix.name", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Unwraps the unused `Result`: `expr.unwrap()`.
struct FixAddUnwrap {
    element: PsiNode<RsExpr>,
}

impl LocalQuickFix for FixAddUnwrap {
    fn family_name(&self) -> String {
        RsBundle::message("inspection.UnusedMustUse.FixAddUnwrap.name", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Unwraps the unused `Result` with a panic message to fill in:
/// `expr.expect("TODO: panic message")`.
struct FixAddExpect {
    anchor: PsiNode<RsExpr>,
}

impl LocalQuickFix for FixAddExpect {
    fn family_name(&self) -> String {
        RsBundle::message("inspection.UnusedMustUse.FixAddExpect.family.name", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

struct InspectionResult {
    description: String,
    fixes: Vec<Box<dyn LocalQuickFix>>,
}

fn inspect_and_propose_fixes(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Option<InspectionResult> {
    todo!()
}

/// `#[tokio::main] async fn main() { ... }` actually doesn't return a `Future`.
fn is_async_hardcoded_proc_macro(db: &RoverDb, function: Option<&PsiNode<RsFunction>>) -> bool {
    todo!()
}

fn check_func_must_use(db: &RoverDb, function: Option<&PsiNode<RsFunction>>) -> Option<String> {
    todo!()
}

/// The description of the problem if a value of type `ty` must be used, adding the fixes
/// specific to the type to `fixes`.
fn check_type_must_use(
    db: &RoverDb,
    ty: &Ty,
    expr: &PsiNode<RsExpr>,
    fixes: &mut Vec<Box<dyn LocalQuickFix>>,
) -> Option<String> {
    todo!()
}

fn has_must_use_attr(db: &RoverDb, item: &AnyRsItemElement) -> bool {
    todo!()
}

/// Analogue of rustc's `unused_must_use`. See also [`RsDoubleMustUseInspection`].
///
/// [`RsDoubleMustUseInspection`]: crate::inspections::lints::RsDoubleMustUseInspection
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnusedMustUseInspection;

impl RsUnusedMustUseInspection {
    fn visit_expr_stmt(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsExprStmt>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsUnusedMustUseInspection {
    fn short_name(&self) -> &'static str {
        "RsUnusedMustUse"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unused.must.use.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(expr_stmt) = node_of::<RsExprStmt>(element) {
            self.visit_expr_stmt(db, &expr_stmt, holder);
        }
    }
}

impl RsLintInspection for RsUnusedMustUseInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedMustUse)
    }
}
