//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsInspectionSuppressor.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsItemElement, PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, LocalQuickFix};

/// The tool id mentioning all inspections in a suppression comment, IntelliJ's
/// `SuppressionUtil.ALL`.
const ALL: &str = "ALL";

/// A `//noinspection <tool ids>` comment, IntelliJ's
/// `SuppressionUtil.SUPPRESS_IN_LINE_COMMENT_PATTERN`. The first group holds the tool ids.
static SUPPRESS_IN_LINE_COMMENT_PATTERN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^//\s*noinspection\s+([a-zA-Z_0-9.-]+(?:\s*,\s*[a-zA-Z_0-9.-]+)*)\s*\w*.*$")
        .expect("invariant: the suppression comment pattern is valid")
});

/// Suppresses inspections for items preceded by a `//noinspection <tool id>` comment.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsInspectionSuppressor;

impl RsInspectionSuppressor {
    /// The fixes suppressing the inspection `tool_id` (or all inspections) for the item
    /// containing `element`.
    pub fn get_suppress_actions(
        &self,
        element: Option<&PsiNode<RsNode>>,
        tool_id: &str,
    ) -> Vec<Box<dyn LocalQuickFix>> {
        vec![
            Box::new(SuppressInspectionFix::new(tool_id, element.cloned())),
            Box::new(SuppressInspectionFix::new(ALL, element.cloned())),
        ]
    }

    /// Whether `element` is inside an item suppressing the inspection `tool_id` with a
    /// leading comment.
    pub fn is_suppressed_for(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
        tool_id: &str,
    ) -> bool {
        todo!()
    }

    fn is_suppressed_by_comment(
        &self,
        db: &RoverDb,
        element: &AnyRsItemElement,
        tool_id: &str,
    ) -> bool {
        todo!()
    }
}

/// Adds (or extends) a `//noinspection <id>` comment before the item containing the context
/// element, IntelliJ's `AbstractBatchSuppressByNoInspectionCommentFix`.
struct SuppressInspectionFix {
    id: String,
    /// Whether the ids already mentioned in an existing comment are replaced by `id`.
    replace_other_suppression_ids: bool,
    context: Option<PsiNode<RsNode>>,
    text: String,
}

impl SuppressInspectionFix {
    fn new(id: &str, context: Option<PsiNode<RsNode>>) -> SuppressInspectionFix {
        let is_all = id == ALL;
        let text = if is_all {
            RsBundle::message("intention.name.suppress.all.inspections.for.item", &[])
        } else {
            RsBundle::message("intention.name.suppress.for.item.with.comment", &[])
        };
        SuppressInspectionFix {
            id: id.to_owned(),
            replace_other_suppression_ids: is_all,
            context,
            text,
        }
    }

    fn get_container(&self, db: &RoverDb) -> Option<AnyRsItemElement> {
        todo!()
    }
}

impl LocalQuickFix for SuppressInspectionFix {
    fn name(&self) -> String {
        self.text.clone()
    }

    fn family_name(&self) -> String {
        "Suppress inspection".to_owned()
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        todo!()
    }
}

/// The comments at the start of the item, possibly separated by whitespace.
fn leading_comments(db: &RoverDb, item: &AnyRsItemElement) -> Vec<SyntaxToken> {
    todo!()
}

/// Whether the comma or space separated `inspections_list` mentions `tool_id` (or all
/// inspections), IntelliJ's `SuppressionUtil.isInspectionToolIdMentioned`.
fn is_inspection_tool_id_mentioned(inspections_list: &str, tool_id: &str) -> bool {
    inspections_list
        .split([',', ' '])
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .any(|id| id == tool_id || id.eq_ignore_ascii_case(ALL))
}
