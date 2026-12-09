//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/lints/RsDeprecationInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::annotator::RsProblemsHolder;
use crate::inspections::RsLocalInspectionTool;
use crate::inspections::lints::rs_lint::RsLint;
use crate::inspections::lints::rs_lint_highlighting_type::RsLintHighlightingType;
use crate::inspections::lints::rs_lint_inspection::{RsLintInspection, node_of};

const DEPRECATED_ATTR_NAME: &str = "deprecated";

const SINCE_PARAM_NAME: &str = "since";
const NOTE_PARAM_NAME: &str = "note";
const REASON_PARAM_NAME: &str = "reason";

/// Reports references to items marked with `#[deprecated]` (or `#[rustc_deprecated]`).
#[derive(Debug, Default, Clone, Copy)]
pub struct RsDeprecationInspection;

impl RsDeprecationInspection {
    fn visit_element(
        &self,
        db: &RoverDb,
        ref_: &PsiNode<RsNode>,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }

    fn check_and_register_as_deprecated(
        &self,
        db: &RoverDb,
        identifier: &SyntaxToken,
        original: &AnyRsElement,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        todo!()
    }
}

impl RsLocalInspectionTool for RsDeprecationInspection {
    fn short_name(&self) -> &'static str {
        "RsDeprecation"
    }

    fn display_name(&self) -> String {
        RsBundle::message("deprecated.item", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if let Some(ref_) = node_of::<RsNode>(element) {
            self.visit_element(db, &ref_, holder);
        }
    }
}

impl RsLintInspection for RsDeprecationInspection {
    fn get_lint(&self, _element: &PsiNode<RsNode>) -> Option<RsLint> {
        Some(RsLint::Deprecated)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DeprecatedAttribute {
    note: Option<String>,
    since: Option<String>,
}

/// The message of the deprecation `attr` of the item referenced as `item`, highlighted as
/// deprecated unless the deprecation only takes effect in a future version.
fn extract_deprecated_message(
    db: &RoverDb,
    attr: &PsiNode<RsMetaItem>,
    item: &str,
) -> (String, RsLintHighlightingType) {
    todo!()
}

/// Whether the deprecation of `attr` is in effect in the current version of its package, as
/// opposed to the future. Assumed when the versions cannot be compared.
fn is_presently_deprecated(db: &RoverDb, attr: &PsiNode<RsMetaItem>, since: Option<&str>) -> bool {
    todo!()
}

fn extract(
    db: &RoverDb,
    attr: &PsiNode<RsMetaItem>,
    note_param_name: &str,
    since_param_name: &str,
) -> DeprecatedAttribute {
    todo!()
}

fn get_by_name(db: &RoverDb, params: &[PsiNode<RsMetaItem>], name: &str) -> Option<String> {
    todo!()
}
