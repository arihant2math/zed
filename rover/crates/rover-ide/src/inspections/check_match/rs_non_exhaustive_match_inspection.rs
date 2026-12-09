//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/checkMatch/RsNonExhaustiveMatchInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_core::check_match::check_match_utils::CheckMatchUtilsRsMatchExprExt as _;
use rover_core::psi::element::PsiNode;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, Severity};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMatchExpr;
use rover_syntax::red::SyntaxElement;

use crate::fixes::add_remaining_arms_fix::{AddRemainingArmsFix, AddWildcardArmFix};
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint_inspection::node_of;
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;
use rover_core::psi::ext::RsMatchExprExt as _;

pub struct RsNonExhaustiveMatchInspection;

impl RsNonExhaustiveMatchInspection {
    fn visit_match_expr(
        &self,
        db: &RoverDb,
        match_expr: &PsiNode<RsMatchExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let Some(patterns) = match_expr.check_exhaustive(db) else {
            return;
        };
        let diagnostic =
            RsDiagnostic::non_exhaustive_match(db, match_expr.clone(), patterns.clone());
        let prepared = diagnostic.prepare(db);
        let highlight_type = match prepared.severity {
            Severity::Info => ProblemHighlightType::Information,
            Severity::Warn => ProblemHighlightType::Warning,
            Severity::Error => ProblemHighlightType::GenericError,
            Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
        };

        let mut fixes: Vec<Box<dyn LocalQuickFix>> = Vec::new();
        if !patterns.is_empty() {
            fixes.push(Box::new(AddRemainingArmsFix::new(
                match_expr.clone(),
                patterns,
            )));
        }
        if !match_expr.arms(db).is_empty() {
            fixes.push(Box::new(AddWildcardArmFix::new(match_expr.clone())));
        }

        let match_range = match_expr.text_range();
        let range_in_element = diagnostic
            .text_range()
            .relative_to(match_range)
            .unwrap_or_else(|| TextRange::up_to(match_range.len()));
        holder.register_problem_with_highlight_type_and_range(
            db,
            match_expr,
            prepared.full_description(),
            highlight_type,
            range_in_element,
            fixes,
        );
    }
}

struct Visitor<'a, 'h> {
    inspection: &'a RsNonExhaustiveMatchInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        if let Some(match_expr) = node_of::<RsMatchExpr>(element) {
            self.inspection
                .visit_match_expr(db, &match_expr, self.holder);
        }
    }
}

impl RsLocalInspectionTool for RsNonExhaustiveMatchInspection {
    fn short_name(&self) -> &'static str {
        "RsNonExhaustiveMatch"
    }

    fn display_name(&self) -> String {
        RsBundle::message("non.exhaustive.match", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            inspection: self,
            holder,
        }
        .visit(db, element);
    }
}
