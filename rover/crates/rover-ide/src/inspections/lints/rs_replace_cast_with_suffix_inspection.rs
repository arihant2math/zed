//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsReplaceCastWithSuffixInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCastExpr, RsExpr};
use rover_syntax::literal::RsLiteralKind;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

const RADIX_PREFIXES: [&str; 3] = ["0x", "0b", "0o"];

/// Reports casts of unsuffixed numeric literals to numeric types, e.g. `1 as u32`, which can be
/// written with a literal suffix, `1u32`.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsReplaceCastWithSuffixInspection;

impl RsReplaceCastWithSuffixInspection {
    fn visit_cast_expr(
        &self,
        db: &RoverDb,
        cast_expr: &PsiNode<RsCastExpr>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsReplaceCastWithSuffixInspection {
    fn short_name(&self) -> &'static str {
        "RsReplaceCastWithSuffix"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.replace.cast.with.suffix.display.name", &[])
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

impl RsLintInspection for RsReplaceCastWithSuffixInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnnecessaryCast)
    }
}

/// Whether `expr` is an unsuffixed literal, possibly negated, that accepts the suffix `suffix`.
fn is_valid_suffix(db: &RoverDb, expr: &PsiNode<RsExpr>, suffix: &str) -> bool {
    todo!()
}

/// Whether the literal `kind` accepts the suffix `suffix`. Integer literals also accept float
/// suffixes (`1f32`) unless they have a radix prefix (`0b11f32` is not allowed).
fn is_valid_literal_suffix(kind: &RsLiteralKind, suffix: &str) -> bool {
    todo!()
}

fn starts_with_radix_prefix(kind: &RsLiteralKind) -> bool {
    RADIX_PREFIXES
        .iter()
        .any(|prefix| kind.text.starts_with(prefix))
}
