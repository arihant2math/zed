//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsDoubleMustUseInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Removes a `#[must_use]` attribute.
struct FixRemoveMustUseAttr {
    element: PsiNode<RsNode>,
}

impl LocalQuickFix for FixRemoveMustUseAttr {
    fn name(&self) -> String {
        RsBundle::message("inspection.DoubleMustUse.FixRemoveMustUseAttr.name", &[])
    }

    fn family_name(&self) -> String {
        self.name()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }

    fn supports_macros(&self) -> bool {
        true
    }
}

/// Analogue of Clippy's `double_must_use`: reports `#[must_use]` on functions returning a
/// `#[must_use]` type.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsDoubleMustUseInspection;

impl RsDoubleMustUseInspection {
    fn visit_function(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsFunction>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsDoubleMustUseInspection {
    fn short_name(&self) -> &'static str {
        "RsDoubleMustUse"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.double.must.use.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::WeakWarning
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(function) = node_of::<RsFunction>(element) {
            self.visit_function(db, &function, holder);
        }
    }
}

impl RsLintInspection for RsDoubleMustUseInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::DoubleMustUse)
    }
}
