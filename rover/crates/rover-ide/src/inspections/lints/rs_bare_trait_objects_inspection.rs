//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsBareTraitObjectsInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsTypeReference;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::framework::annotator::{HighlightSeverity, RsProblemsHolder};
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Reports trait objects without `dyn` (`bare_trait_objects`) in the 2018 edition and later.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsBareTraitObjectsInspection;

impl RsBareTraitObjectsInspection {
    fn visit_type_reference(
        &self,
        db: &RoverDb,
        type_reference: &PsiNode<RsTypeReference>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsBareTraitObjectsInspection {
    fn short_name(&self) -> &'static str {
        "RsBareTraitObjects"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.bare.trait.objects.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(type_reference) = node_of::<RsTypeReference>(element) {
            self.visit_type_reference(db, &type_reference, holder);
        }
    }
}

impl RsLintInspection for RsBareTraitObjectsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::BareTraitObjects)
    }
}

/// Replaces a bare trait object `Trait` with `dyn Trait`.
struct AddDynKeywordFix {
    element: PsiNode<RsTypeReference>,
}

impl LocalQuickFix for AddDynKeywordFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.add.dyn.keyword.to.trait.object", &[])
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
