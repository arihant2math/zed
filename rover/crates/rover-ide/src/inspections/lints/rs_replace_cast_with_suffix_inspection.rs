//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsReplaceCastWithSuffixInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::types::extensions::ExtensionsRsTypeReferenceExt as _;
use rover_core::types::ty::{TyFloat, TyKind};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsCastExpr, RsExpr};
use rover_syntax::literal::{RsLitExprExt as _, RsLiteralKind, RsLiteralKindKind};
use rover_syntax::red::SyntaxElement;

use crate::fixes::ReplaceCastWithLiteralSuffixFix;
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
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
        let node = cast_expr.syntax_node(db);
        let (Some(expr), Some(type_reference)) = (node.expr(), node.type_reference()) else {
            return;
        };
        let type_text = type_reference.syntax().text().to_string();
        let ty = PsiNode::new(type_reference).raw_type(db);
        if !matches!(ty.kind(), TyKind::Integer(..) | TyKind::Float(..)) {
            return;
        }
        if ty.aliased_by().is_some() {
            return;
        }
        if !is_valid_suffix(db, &PsiNode::new(expr), &type_text) {
            return;
        }
        self.register_lint_problem(
            db,
            holder,
            cast_expr,
            RsBundle::message(
                "inspection.message.can.be.replaced.with.literal.suffix",
                &[],
            ),
            RsLintHighlightingType::WEAK_WARNING,
            vec![Box::new(ReplaceCastWithLiteralSuffixFix::new(
                db,
                cast_expr.clone(),
            ))],
        );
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
    let literal = match expr.syntax_node(db) {
        RsExpr::LitExpr(literal) => literal,
        // `-1` is a unary expression
        RsExpr::UnaryExpr(unary) => {
            if unary.minus().is_none() {
                return false;
            }
            match unary.expr() {
                Some(RsExpr::LitExpr(literal)) => literal,
                _ => return false,
            }
        }
        _ => return false,
    };
    let Some(kind) = literal.kind() else {
        return false;
    };
    kind.kind != RsLiteralKindKind::Boolean
        && kind.suffix().is_none()
        && is_valid_literal_suffix(&kind, suffix)
}

/// Whether the literal `kind` accepts the suffix `suffix`. Integer literals also accept float
/// suffixes (`1f32`) unless they have a radix prefix (`0b11f32` is not allowed).
fn is_valid_literal_suffix(kind: &RsLiteralKind, suffix: &str) -> bool {
    if kind.kind == RsLiteralKindKind::Integer
        && TyFloat::NAMES.contains(&suffix)
        && !starts_with_radix_prefix(kind)
    {
        return true;
    }
    kind.valid_suffixes().contains(&suffix)
}

fn starts_with_radix_prefix(kind: &RsLiteralKind) -> bool {
    RADIX_PREFIXES
        .iter()
        .any(|prefix| kind.text.starts_with(prefix))
}
