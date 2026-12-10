//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsConstReferStaticInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::lang_core::compiler_feature::{CompilerFeature, FeatureAvailability};
use rover_core::psi::element::{AnyRsElement, FromPsiNode, PsiNode, RsNode};
use rover_core::psi::ext::{RsConstContextKind, RsConstantExt, RsExprExt, RsReferenceElement};
use rover_core::utils::rs_diagnostic::{RsDiagnostic, RsDiagnosticKind, Severity};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstant, RsExpr, RsPath, RsPathExpr, RsPathType};
use rover_syntax::red::SyntaxElement;

use crate::framework::annotator::{HighlightSeverity, ProblemHighlightType};
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Inspection that detects the E0013 error: constants referring to statics.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsConstReferStaticInspection;

impl RsLocalInspectionTool for RsConstReferStaticInspection {
    fn short_name(&self) -> &'static str {
        "RsConstReferStatic"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.const.refer.static.display.name", &[])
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
        let Some(node) = element.as_node() else {
            return;
        };
        let psi = PsiNode::new(RsNode::from(node.clone()));
        if let Some(path_expr) = PsiNode::<RsPathExpr>::from_psi_node(psi.clone()) {
            let const_context = psi
                .cast::<RsExpr>()
                .and_then(|expr| expr.classify_const_context(db));
            if let (Some(const_context), Some(path)) = (const_context, path_expr.path(db)) {
                check_path_in_const_context(db, self.holder, &path, const_context);
            }
        } else if let Some(path_type) = PsiNode::<RsPathType>::from_psi_node(psi) {
            if let Some(path) = path_type.path(db) {
                check_path_in_const_context(
                    db,
                    self.holder,
                    &path,
                    RsConstContextKind::ConstGenericArgument,
                );
            }
        }
    }
}

fn check_path_in_const_context(
    db: &RoverDb,
    holder: &mut RsProblemsHolder<'_>,
    path: &PsiNode<RsPath>,
    const_context: RsConstContextKind,
) {
    let Some(constant) = path
        .reference(db)
        .and_then(|reference| reference.resolve(db))
        .and_then(|resolved| resolved.cast::<PsiNode<RsConstant>>())
    else {
        return;
    };
    if constant.is_const(db) {
        return;
    }
    if CompilerFeature::const_refs_to_static().availability(db, path)
        == FeatureAvailability::Available
    {
        return;
    }
    let Some(element) = AnyRsElement::from_psi_node(path.upcast()) else {
        return;
    };
    let diagnostic = RsDiagnostic::new(
        path.node_key(),
        RsDiagnosticKind::ConstItemReferToStaticError {
            element,
            const_context,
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
        path,
        prepared.full_description(),
        highlight_type,
        Vec::new(),
    );
}
