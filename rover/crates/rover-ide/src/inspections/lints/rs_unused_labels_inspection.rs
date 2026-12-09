//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsUnusedLabelsInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiElement as _, PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt as _, RsLabelDeclExt as _, RsReferenceElement as _};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsLabel, RsLabelDecl};
use rover_syntax::red::SyntaxElement;

use crate::fixes::remove_element_fix::RemoveElementFix;
use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

/// Analogue of rustc's `unused_labels`.
#[derive(Debug, Default, Clone, Copy)]
pub struct RsUnusedLabelsInspection;

impl RsUnusedLabelsInspection {
    fn visit_label_decl(
        &self,
        db: &RoverDb,
        o: &PsiNode<RsLabelDecl>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        if is_label_used(db, o) {
            return;
        }
        let Some(syntax) = o.try_syntax(db) else {
            return;
        };
        self.register_lint_problem(
            db,
            holder,
            o,
            RsBundle::message("inspection.UnusedLabels.description", &[]),
            RsLintHighlightingType::UNUSED_SYMBOL,
            vec![Box::new(RemoveElementFix::with_element_text(
                SyntaxElement::Node(syntax),
            ))],
        );
    }
}

/// Whether some reference to the label is found: first among the labels of its owner, then
/// anywhere, which also covers references from macro call bodies.
fn is_label_used(db: &RoverDb, label_decl: &PsiNode<RsLabelDecl>) -> bool {
    let target = AnyRsElement::from(label_decl.clone());
    let owner = label_decl.owner(db).psi();
    let used_in_owner = owner.try_syntax(db).is_some_and(|owner| {
        owner
            .descendants()
            .filter_map(|node| PsiNode::new(RsNode::from(node)).cast::<RsLabel>())
            .filter_map(|label| label.reference(db))
            .any(|reference| reference.is_reference_to(db, &target))
    });
    used_in_owner || !label_decl.search_references(db, None).is_empty()
}

impl RsLocalInspectionTool for RsUnusedLabelsInspection {
    fn short_name(&self) -> &'static str {
        "RsUnusedLabels"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.rs.unused.labels.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(label_decl) = node_of::<RsLabelDecl>(element) {
            self.visit_label_decl(db, &label_decl, holder);
        }
    }
}

impl RsLintInspection for RsUnusedLabelsInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::UnusedLabels)
    }
}
