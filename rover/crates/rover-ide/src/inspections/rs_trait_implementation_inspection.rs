//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsTraitImplementationInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Checks trait impls: missing members (E0046), members not in the trait (E0407, E0437,
/// E0438), members of the wrong kind (E0323, E0324, E0325) and methods whose `self` parameter
/// (E0185, E0186) or number of parameters (E0050) differs from the trait.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsTraitImplementationInspection;

impl RsLocalInspectionTool for RsTraitImplementationInspection {
    fn short_name(&self) -> &'static str {
        "RsTraitImplementation"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.trait.implementation.display.name", &[])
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
        todo!()
    }
}

/// Compares the `self` parameter and the number of parameters of the method `fn_` to those
/// of the trait method `super_fn` it implements.
fn check_trait_fn_impl_params(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    fn_: &PsiNode<RsFunction>,
    super_fn: &PsiNode<RsFunction>,
    trait_name: &str,
) {
    todo!()
}
