//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsUnresolvedReferenceInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::import::ImportCandidate;
use rover_core::psi::element::{PsiNode, RsElement};
use rover_core::psi::ext::RsReferenceElement;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::red::SyntaxElement;

use crate::framework::action::LocalQuickFix;
use crate::framework::annotator::HighlightSeverity;
use crate::inspections::import::auto_import_fix::Context as AutoImportFixContext;
use crate::inspections::rs_local_inspection_tool::{RsLocalInspectionTool, RsProblemsHolder};
use crate::inspections::rs_with_macros_inspection_visitor::RsWithMacrosInspectionVisitor;

/// Reports unresolved paths, method calls and `extern crate` items, offering to import
/// the referenced items.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RsUnresolvedReferenceInspection {
    /// Whether unresolved references without import candidates whose resolution depends on
    /// types (and thus has a possibly high false positive rate) are not reported.
    pub ignore_without_quick_fix: bool,
}

impl Default for RsUnresolvedReferenceInspection {
    fn default() -> RsUnresolvedReferenceInspection {
        RsUnresolvedReferenceInspection {
            ignore_without_quick_fix: true,
        }
    }
}

/// Whether a path is unresolved and how to import the items it may refer to.
#[derive(Debug, Clone)]
pub struct PathInfo {
    pub is_path_unresolved: bool,
    pub context: Option<AutoImportFixContext>,
}

impl RsUnresolvedReferenceInspection {
    /// Whether `path` is unresolved and the import context for it; `None` if the path should
    /// not be reported at all.
    pub fn process_path(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<PathInfo> {
        todo!()
    }

    fn register_problem(
        &self,
        db: &RoverDb,
        holder: &mut RsProblemsHolder<'_>,
        element: &impl RsReferenceElement,
        context: Option<AutoImportFixContext>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsUnresolvedReferenceInspection {
    fn short_name(&self) -> &'static str {
        "RsUnresolvedReference"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.message.unresolved.reference2", &[])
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
    inspection: &'a RsUnresolvedReferenceInspection,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl RsWithMacrosInspectionVisitor for Visitor<'_, '_> {
    fn visit_element(&mut self, db: &RoverDb, element: &SyntaxElement) {
        todo!()
    }
}

/// Whether name resolution of `element` somehow depends on type information, e.g. on type
/// inference or the presence of impls.
fn is_type_dependent_path(db: &RoverDb, element: &impl RsReferenceElement) -> bool {
    todo!()
}

/// The import fixes for `element`, and the fix qualifying the path if there is a single
/// candidate.
fn create_quick_fixes(
    db: &RoverDb,
    candidates: Option<&[ImportCandidate]>,
    element: &impl RsReferenceElement,
    context: Option<&AutoImportFixContext>,
) -> Vec<Box<dyn LocalQuickFix>> {
    todo!()
}

pub trait RsUnresolvedReferenceInspectionExt {
    /// Whether unresolved references in the element are not reported: the element is under
    /// `#[cfg(test)]` of a crate with cyclic dev-dependencies.
    fn should_ignore_unresolved_reference(&self, db: &RoverDb) -> bool;
}

impl<T: RsElement + ?Sized> RsUnresolvedReferenceInspectionExt for T {
    fn should_ignore_unresolved_reference(&self, db: &RoverDb) -> bool {
        todo!()
    }
}
