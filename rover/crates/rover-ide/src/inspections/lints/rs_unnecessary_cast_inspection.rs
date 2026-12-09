//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnnecessaryCastInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCastExpr, RsExpr};
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Analogue of Clippy's `unnecessary_cast`: reports casts of an expression to its own type.
///
/// Casts involving type aliases are not reported: an alias like `c_ulong` may be a different
/// type on another platform, and an alias like `type AudioFloat = f32` may change during
/// development while `0.0 as AudioFloat` stays correct. Casts of unsuffixed number literals are
/// not reported either: removing `as i32` from `let a = 1 as i32` may change the inferred type
/// of `a`.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnnecessaryCastInspection;

impl RsUnnecessaryCastInspection {
    fn visit_cast_expr(
        &self,
        db: &RoverDb,
        cast_expr: &PsiNode<RsCastExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsUnnecessaryCastInspection {
    fn short_name(&self) -> &'static str {
        "RsUnnecessaryCast"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unnecessary.cast.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(cast_expr) = node_of::<RsCastExpr>(element) {
            self.visit_cast_expr(db, &cast_expr, holder);
        }
    }
}

impl RsLintInspection for RsUnnecessaryCastInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnnecessaryCast)
    }
}

/// Whether `ty` or any type inside it is named by a type alias.
fn is_alias(ty: &Ty) -> bool {
    todo!()
}

fn is_unsuffixed_number(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
    todo!()
}

fn contains_unknown(ty: &Ty) -> bool {
    todo!()
}
