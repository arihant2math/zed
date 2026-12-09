//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsLiteralOutOfRangeInspection.kt

use rover_base::bundle::RsBundle;
use rover_cargo::project::workspace::PackageOrigin;
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsElementExt, RsLitExprExt, RsReferenceElement};
use rover_core::types::extensions::ExtensionsRsExprExt;
use rover_core::types::ty::{Ty, TyInteger, TyKind};
use rover_core::utils::evaluation::ConstExprEvaluatorTyIntegerExt;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsExpr, RsLetDecl, RsLitExpr, RsNamedFieldDecl, RsPat, RsStructLiteralField, RsUnaryExpr,
};
use rover_syntax::red::SyntaxElement;
use rustc_hash::FxHashSet;

use crate::fixes::convert_type_reference_fix::ConvertTypeReferenceFix;
use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Detects integer literals out of the range of their type (for the types narrower than
/// `i32` and `u32`).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsLiteralOutOfRangeInspection;

impl RsLocalInspectionTool for RsLiteralOutOfRangeInspection {
    fn short_name(&self) -> &'static str {
        "RsLiteralOutOfRange"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.literal.out.of.range.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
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
        let Some(expr) = element
            .as_node()
            .and_then(|node| RsLitExpr::cast(node.clone()))
            .map(PsiNode::new)
        else {
            return;
        };
        let Some(expected_ty) = expr.cast::<RsExpr>().map(|it| it.type_(db)) else {
            return;
        };
        let TyKind::Integer(integer, _) = expected_ty.kind() else {
            return;
        };
        let integer = *integer;
        // Not supported, (should we even support them?)
        if matches!(
            integer,
            TyInteger::U128
                | TyInteger::I128
                | TyInteger::I32
                | TyInteger::U64
                | TyInteger::I64
                | TyInteger::USize
        ) {
            return;
        }
        let Some(value) = expr.integer_value(db) else {
            return;
        };

        let is_negative = expr
            .context(db)
            .and_then(|context| context.cast::<RsUnaryExpr>())
            .is_some_and(|unary| unary.syntax_node(db).minus().is_some());
        let numeric_value = if is_negative { -value } else { value };
        if integer.valid_values_range().contains(&numeric_value) {
            return;
        }
        let fix = find_quick_fix(db, &expr, integer, numeric_value);
        let diagnostic = RsDiagnostic::new(
            expr.node_key(),
            RsDiagnosticKind::LiteralOutOfRange {
                value: numeric_value.to_string(),
                ty: render(db, &expected_ty),
                fix: None,
            },
        );
        let prepared = diagnostic.prepare(db);
        let highlight_type = match prepared.severity {
            Severity::Info => ProblemHighlightType::Information,
            Severity::Warn => ProblemHighlightType::Warning,
            Severity::Error => ProblemHighlightType::GenericError,
            Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
        };
        self.holder.register_problem_with_highlight_type(
            db,
            &expr,
            prepared.full_description(),
            highlight_type,
            fix.into_iter().collect(),
        );
    }
}

/// A fix changing the declared type of the binding or field initialized with `expr` to a type
/// that can hold `overflown_value`.
fn find_quick_fix(
    db: &RoverDb,
    expr: &PsiNode<RsLitExpr>,
    current_type: TyInteger,
    overflown_value: i64,
) -> Option<Box<dyn LocalQuickFix>> {
    let proposed_ty = find_type_upgrade(current_type, overflown_value)?;
    let parent = expr.context(db)?;
    if let Some(let_decl) = parent.cast::<RsLetDecl>() {
        let decl = let_decl.syntax_node(db);
        let Some(RsPat::PatIdent(pat)) = decl.pat() else {
            return None;
        };
        let identifier = pat.pat_binding()?.identifier()?;
        let type_reference = let_decl.type_reference(db)?;
        return Some(Box::new(ConvertTypeReferenceFix::new(
            db,
            type_reference,
            identifier.text().to_owned(),
            Ty::integer(proposed_ty),
        )));
    }
    if let Some(field) = parent.cast::<RsStructLiteralField>() {
        let field_decl = field
            .reference(db)?
            .resolve(db)?
            .cast::<PsiNode<RsNamedFieldDecl>>()?;
        let type_reference = field_decl.type_reference(db)?;
        if field_decl.containing_crate(db).origin() != PackageOrigin::Workspace {
            return None;
        }
        let identifier = field_decl.syntax_node(db).identifier()?;
        return Some(Box::new(ConvertTypeReferenceFix::new(
            db,
            type_reference,
            identifier.text().to_owned(),
            Ty::integer(proposed_ty),
        )));
    }
    None
}

/// The first integer type from `current_type` on (in the order of [`TyInteger::VALUES`]) that
/// can hold `overflown_value`.
fn find_type_upgrade(current_type: TyInteger, overflown_value: i64) -> Option<TyInteger> {
    TyInteger::VALUES
        .into_iter()
        .skip(current_type.ordinal())
        .find(|it| it.valid_values_range().contains(&overflown_value))
}

fn render(db: &RoverDb, ty: &Ty) -> String {
    ty.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &FxHashSet::default(),
        true,
        false,
        true,
        true,
    )
}
