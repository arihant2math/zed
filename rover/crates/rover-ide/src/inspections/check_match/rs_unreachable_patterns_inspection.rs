//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/checkMatch/RsUnreachablePatternsInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::check_match::check_match_utils::{
    CheckMatchUtilsMatrixExt as _, CheckMatchUtilsRsMatchArmsExt as _,
};
use rover_core::check_match::pattern::Pattern;
use rover_core::check_match::usefulness::is_useful;
use rover_core::psi::element::{PsiElement as _, PsiNode, RsNode};
use rover_core::psi::ext::{
    PsiElementExt as _, PsiElementSyntaxElementExt as _, RsElementExt as _, RsMatchArmExt as _,
    RsMatchExprExt as _,
};
use rover_core::types::extensions::ExtensionsRsExprExt as _;
use rover_core::types::infer::fold::FoldExt as _;
use rover_core::types::ty::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsMatchArm, RsMatchExpr, RsPat};
use rover_syntax::red::SyntaxElement;

use crate::fixes::substitute_text_fix::SubstituteTextFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::node_of;
use crate::inspections::lints::{RsLint, RsLintInspection};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

pub struct RsUnreachablePatternsInspection;

impl RsUnreachablePatternsInspection {
    fn visit_match_expr(
        &self,
        db: &RoverDb,
        match_expr: &PsiNode<RsMatchExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let Some(expr) = match_expr.expr(db) else {
            return;
        };
        if expr.type_(db).contains_ty_of_class(Ty::is_unknown) {
            return;
        }
        self.check_unreachable_patterns(db, match_expr, holder);
    }

    fn check_unreachable_patterns(
        &self,
        db: &RoverDb,
        match_: &PsiNode<RsMatchExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let arms = match_.arms(db);
        let Ok(matrix) = arms.calculate_matrix(db) else {
            return;
        };
        if matrix.is_empty() || !matrix.is_well_typed() {
            return;
        }

        #[allow(deprecated)]
        let arm_pats: Vec<PsiNode<RsPat>> = arms.iter().flat_map(|arm| arm.pat_list(db)).collect();
        let crate_root = match_.crate_root(db);
        let mut seen: Vec<Vec<Pattern>> = Vec::new();

        for (patterns, arm_pat) in matrix.into_iter().zip(&arm_pats) {
            let Ok(useful) = is_useful(db, &seen, &patterns, false, crate_root.as_ref(), true)
            else {
                return;
            };
            let arm = arm_pat.ancestor_strict::<PsiNode<RsMatchArm>>(db);
            if !useful.is_useful() {
                let Some(arm) = &arm else {
                    return;
                };
                let fix = unreachable_fix(db, match_, arm, arm_pat);
                self.register_lint_problem(
                    db,
                    holder,
                    arm_pat,
                    RsBundle::message("inspection.message.unreachable.pattern", &[]),
                    RsLintHighlightingType::DEFAULT,
                    fix.into_iter()
                        .map(|fix| Box::new(fix) as Box<dyn LocalQuickFix>)
                        .collect(),
                );
            }

            // If the arm is not guarded, we have "seen" the pattern
            let guarded = arm
                .as_ref()
                .is_some_and(|arm| arm.syntax_node(db).match_arm_guard().is_some());
            if !guarded {
                seen.push(patterns);
            }
        }
    }
}

/// Deletes the whole arm if it consists of a single pattern, otherwise only ` | <pat>`.
fn unreachable_fix(
    db: &RoverDb,
    match_: &PsiNode<RsMatchExpr>,
    arm: &PsiNode<RsMatchArm>,
    arm_pat: &PsiNode<RsPat>,
) -> Option<SubstituteTextFix> {
    let file = match_.containing_file(db)?;
    #[allow(deprecated)]
    let single_pat = arm.pat_list(db).len() == 1;
    if single_pat {
        return SubstituteTextFix::delete(
            db,
            RsBundle::message("intention.name.remove.unreachable.match.arm", &[]),
            &file,
            arm.range_with_prev_space(db),
        );
    }

    let separator_range = SyntaxElement::Node(arm_pat.syntax(db))
        .get_prev_non_comment_sibling()
        .filter(|prev| prev.kind() == SyntaxKind::OR.raw())
        .map(|or| {
            let prev = or.prev_sibling_or_token();
            match prev {
                Some(prev) if prev.kind() == SyntaxKind::WHITE_SPACE.raw() => {
                    or.text_range().cover(prev.text_range())
                }
                _ => or.text_range(),
            }
        });
    let mut range = arm_pat.range_with_prev_space(db);
    if let Some(separator_range) = separator_range {
        range = range.cover(separator_range);
    }
    SubstituteTextFix::delete(
        db,
        RsBundle::message("intention.name.remove.unreachable.pattern", &[]),
        &file,
        range,
    )
}

struct Visitor<'a, 'h> {
    inspection: &'a RsUnreachablePatternsInspection,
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

impl RsLocalInspectionTool for RsUnreachablePatternsInspection {
    fn short_name(&self) -> &'static str {
        "RsUnreachablePatterns"
    }

    fn display_name(&self) -> String {
        RsBundle::message("unreachable.patterns", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        Visitor {
            inspection: self,
            holder,
        }
        .visit(db, element);
    }
}

impl RsLintInspection for RsUnreachablePatternsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnreachablePattern)
    }
}
