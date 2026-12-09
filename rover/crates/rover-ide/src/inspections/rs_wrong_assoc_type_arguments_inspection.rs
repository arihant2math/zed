//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsWrongAssocTypeArgumentsInspection.kt

use indexmap::IndexMap;
use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsAssocTypeBinding, RsPath, RsTraitItem, RsTypeAlias};
use rover_syntax::red::SyntaxElement;
use smol_str::SmolStr;

use crate::framework::annotator::HighlightSeverity;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

pub use rover_core::utils::rs_diagnostic::MissingAssocTypeBinding;

/// Inspection that detects the E0191 and E0220 errors: missing and unknown associated type
/// bindings of trait references.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsWrongAssocTypeArgumentsInspection;

impl RsLocalInspectionTool for RsWrongAssocTypeArgumentsInspection {
    fn short_name(&self) -> &'static str {
        "RsWrongAssocTypeArguments"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.wrong.assoc.type.arguments.display.name", &[])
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

/// Checks the associated type bindings of `path`, the path of the trait reference or the
/// path type `element`.
fn check_assoc_types(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &AnyRsElement,
    path: &PsiNode<RsPath>,
) {
    todo!()
}

/// Reports the bindings of associated types that `trait_` doesn't have.
fn check_unknown_assoc_types(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    assoc_arguments: &IndexMap<SmolStr, PsiNode<RsAssocTypeBinding>>,
    assoc_types: &IndexMap<SmolStr, PsiNode<RsTypeAlias>>,
    trait_: &PsiNode<RsTraitItem>,
) {
    todo!()
}

/// Reports the associated types of `required_assoc_types` that are not bound.
fn check_missing_assoc_types(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    element: &AnyRsElement,
    assoc_argument_map: &IndexMap<SmolStr, PsiNode<RsAssocTypeBinding>>,
    required_assoc_types: &IndexMap<SmolStr, PsiNode<RsTypeAlias>>,
) {
    todo!()
}

/// Whether `element` is the trait reference of an `impl Trait` type, as in
/// `fn foo(_: impl Trait)`.
fn is_impl_trait(db: &RoverDb, element: &AnyRsElement) -> bool {
    todo!()
}
