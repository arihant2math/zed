//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsMainFunctionNotFoundInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::crate_::CrateExt;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use rover_core::psi::element::AnyRsItemElement;
use rover_core::psi::ext::{
    RsDocAndAttributeOwnerExt, RsElementExt, RsItemsOwnerExt, RsMod, RsNamedElement,
};
use rover_core::psi::rs_file::RsFile;
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxElement;

use crate::fixes::AddMainFnFix;
use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};

/// Detects crate roots of binary crates without a `main` function (E0601).
#[derive(Debug, Clone, Copy, Default)]
pub struct RsMainFunctionNotFoundInspection;

impl RsLocalInspectionTool for RsMainFunctionNotFoundInspection {
    fn short_name(&self) -> &'static str {
        "RsMainFunctionNotFound"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.main.function.not.found.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        let Some(node) = element.as_node() else {
            return;
        };
        if node.parent().is_some() {
            return;
        }
        if let Some(file) = RsFile::from_root(node) {
            visit_file(db, &file, holder);
        }
    }
}

/// Reports `file` if it is the root of a crate that must have a `main` function but has
/// none.
fn visit_file(db: &RoverDb, file: &RsFile, holder: &mut RsProblemsHolder<'_>) {
    let psi = file.psi_node();
    if file
        .syntax_node(db)
        .syntax()
        .children()
        .any(|child| child.kind() == SyntaxKind::ERROR.raw())
    {
        return;
    }
    let Some(crate_) = file.containing_crate(db).as_not_fake() else {
        return;
    };
    if !crate_.kind().can_have_main_function() || !psi.is_crate_root(db) {
        return;
    }
    if psi.query_attributes(db).has_attribute(db, "no_main") {
        return;
    }
    if CompilerFeature::start().availability(db, file) == FeatureAvailability::Available {
        return;
    }
    let has_main_function = psi.process_expanded_items_except_impls_and_uses(db, |item| {
        matches!(item, AnyRsItemElement::Function(function) if function.name(db).as_deref() == Some("main"))
    });
    if has_main_function {
        return;
    }
    let diagnostic = RsDiagnostic::new(
        psi.node_key(),
        RsDiagnosticKind::MainFunctionNotFound {
            file: psi.clone(),
            crate_name: crate_.presentable_name().into(),
        },
    );
    let prepared = diagnostic.prepare(db);
    let highlight_type = match prepared.severity {
        Severity::Info => ProblemHighlightType::Information,
        Severity::Warn => ProblemHighlightType::Warning,
        Severity::Error => ProblemHighlightType::GenericError,
        Severity::UnknownSymbol => ProblemHighlightType::LikeUnknownSymbol,
    };
    holder.register_problem_with_highlight_type(
        db,
        file,
        prepared.full_description(),
        highlight_type,
        vec![Box::new(AddMainFnFix::new(file.clone()))],
    );
}
