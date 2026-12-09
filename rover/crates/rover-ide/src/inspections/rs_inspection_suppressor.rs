//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/inspections/RsInspectionSuppressor.kt

use std::iter;
use std::sync::LazyLock;

use regex::Regex;
use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsItemElement, PsiElement, PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::text_edit::TextEdit;
use rover_syntax::token_type::RS_COMMENTS;

use crate::framework::action::{ActionContext, LocalQuickFix};

/// The tool id mentioning all inspections in a suppression comment, IntelliJ's
/// `SuppressionUtil.ALL`.
const ALL: &str = "ALL";

/// IntelliJ's `SuppressionUtilCore.SUPPRESS_INSPECTIONS_TAG_NAME`.
const SUPPRESS_INSPECTIONS_TAG_NAME: &str = "noinspection";

/// The line comment prefix of the Rust commenter.
const LINE_COMMENT_PREFIX: &str = "//";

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
        element
            .ancestors_of_type::<AnyRsItemElement>(db)
            .any(|item| self.is_suppressed_by_comment(db, &item, tool_id))
    }

    fn is_suppressed_by_comment(
        &self,
        db: &RoverDb,
        element: &AnyRsItemElement,
        tool_id: &str,
    ) -> bool {
        leading_comments(db, element).iter().any(|comment| {
            SUPPRESS_IN_LINE_COMMENT_PATTERN
                .captures(comment.text())
                .and_then(|captures| captures.get(1))
                .is_some_and(|ids| is_inspection_tool_id_mentioned(ids.as_str(), tool_id))
        })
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
        self.context.as_ref()?.ancestor_or_self(db)
    }

    /// The edit adding the id of the fix to the suppression comment `comment`.
    fn replace_suppression_comment(&self, comment: &SyntaxToken) -> Option<TextEdit> {
        let old_text = comment.text();
        if !self.replace_other_suppression_ids
            && old_text.contains(&self.id)
            && words_in(old_text).any(|word| word == self.id)
        {
            return None;
        }
        let new_text = if self.replace_other_suppression_ids {
            format!("{SUPPRESS_INSPECTIONS_TAG_NAME} {}", self.id)
        } else {
            format!("{},{}", &old_text[LINE_COMMENT_PREFIX.len()..], self.id)
        };
        Some(TextEdit::replace(
            comment.text_range(),
            format!("{LINE_COMMENT_PREFIX}{new_text}"),
        ))
    }

    /// The edit adding a new suppression comment before `container`.
    fn create_suppression(&self, container: &SyntaxNode) -> TextEdit {
        let indent = container
            .first_token()
            .and_then(|token| token.prev_token())
            .filter(|token| token.kind() == SyntaxKind::WHITE_SPACE.raw())
            .and_then(|space| {
                space
                    .text()
                    .rsplit_once('\n')
                    .map(|(_, indent)| indent.to_owned())
            })
            .unwrap_or_default();
        TextEdit::insert(
            container.text_range().start(),
            format!(
                "{LINE_COMMENT_PREFIX}{SUPPRESS_INSPECTIONS_TAG_NAME} {}\n{indent}",
                self.id
            ),
        )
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
        let db = ctx.db;
        let Some(container) = self.get_container(db) else {
            return;
        };
        let container = container.syntax(db);
        let Some(file_id) = container.file_id() else {
            return;
        };
        let previous_comment = iter::successors(
            container.prev_sibling_or_token(),
            SyntaxElement::prev_sibling_or_token,
        )
        .find(|element| element.kind() != SyntaxKind::WHITE_SPACE.raw())
        .and_then(SyntaxElement::into_token)
        .filter(|token| RS_COMMENTS.contains(token.kind()) && is_suppression_comment(token.text()));
        let edit = match previous_comment {
            Some(comment) => self.replace_suppression_comment(&comment),
            None => Some(self.create_suppression(&container)),
        };
        if let Some(edit) = edit
            && let Err(error) = ctx.transaction.add_file_edit(file_id, edit)
        {
            tracing::error!("cannot suppress `{}`: {error}", self.id);
        }
    }
}

/// The comments at the start of the item, possibly separated by whitespace.
fn leading_comments(db: &RoverDb, item: &AnyRsItemElement) -> Vec<SyntaxToken> {
    iter::successors(item.syntax(db).first_child_or_token(), |element| {
        element.next_sibling_or_token().filter(|next| {
            next.kind() == SyntaxKind::WHITE_SPACE.raw() || RS_COMMENTS.contains(next.kind())
        })
    })
    .filter_map(SyntaxElement::into_token)
    .filter(|token| RS_COMMENTS.contains(token.kind()))
    .collect()
}

/// Whether the line comment starts with the suppression tag, IntelliJ's
/// `SuppressionUtil.isSuppressionComment`.
fn is_suppression_comment(text: &str) -> bool {
    text.strip_prefix(LINE_COMMENT_PREFIX).is_some_and(|rest| {
        rest.trim_start_matches(' ')
            .starts_with(SUPPRESS_INSPECTIONS_TAG_NAME)
    })
}

/// The words of `text`, IntelliJ's `StringUtil.getWordsIn`.
fn words_in(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '$'))
        .filter(|word| !word.is_empty())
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
