//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWrongGenericArgumentsNumberInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{AnyRsGenericDeclaration, AnyRsMethodOrPath};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPath, RsTypeArgumentList};
use rover_syntax::red::SyntaxElement;

use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Inspection that detects the E0107 error: a wrong number of generic arguments.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsWrongGenericArgumentsNumberInspection;

impl RsWrongGenericArgumentsNumberInspection {
    /// Generic declaration checks don't apply to `Fn` traits and `Self`.
    fn is_path_valid(&self, db: &RoverDb, path: Option<&PsiNode<RsPath>>) -> bool {
        todo!()
    }

    fn check_type_arguments(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        element: &AnyRsMethodOrPath,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsWrongGenericArgumentsNumberInspection {
    fn short_name(&self) -> &'static str {
        "RsWrongGenericArgumentsNumber"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.rs.wrong.generic.arguments.number.display.name",
            &[],
        )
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

struct Visitor<'a, 'h> {
    inspection: &'a RsWrongGenericArgumentsNumberInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}

/// Removes the extra generic arguments, or adds the missing ones.
fn get_fixes(
    db: &RoverDb,
    declaration: &AnyRsGenericDeclaration,
    element: &AnyRsMethodOrPath,
    actual_args: usize,
    expected_total_params: usize,
) -> Vec<Box<dyn LocalQuickFix>> {
    todo!()
}

/// The generic arguments of the path or method call and the generic declaration it resolves
/// to; `None` if it doesn't resolve to a generic declaration.
pub fn get_type_arguments_and_declaration(
    db: &RoverDb,
    path_or_method_call: &AnyRsMethodOrPath,
) -> Option<(Option<PsiNode<RsTypeArgumentList>>, AnyRsGenericDeclaration)> {
    todo!()
}
