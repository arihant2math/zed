//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/lint/RsLintCompletionProvider.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_core::lang_core::rs_psi_pattern::RsPsiPattern;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::{RsPathExt, RsReferenceElementBase};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsMetaItem, RsPath};
use rover_syntax::pattern::{ProcessingContext, PsiPattern, psi_element, psi_element_of};

use super::lint::Lint;
use crate::completion::lookup_elements::LookupElementsLookupElementExt;
use crate::completion::{ElementKind, RsLookupElementProperties};
use crate::framework::completion::{CompletionParameters, CompletionResultSet, LookupElement};

const GROUP_ICON: RsIcon = RsIcons::ATTRIBUTE.multiple();

/// Completes the lints of `lints` inside the lint attributes (`allow`, `warn`, `deny`,
/// `forbid`) when the path being completed is qualified by `prefix`.
pub trait RsLintCompletionProvider {
    fn prefix(&self) -> &'static str {
        ""
    }

    fn lints(&self) -> &'static [Lint];

    fn add_completions(
        &self,
        db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(path) = position_path(parameters) else {
            return;
        };
        if self.get_path_prefix(db, &path) != self.prefix() {
            return;
        }
        for lint in self.lints() {
            self.add_lint_to_completion(result, lint, None);
        }
    }

    fn add_lint_to_completion(
        &self,
        result: &mut CompletionResultSet,
        lint: &Lint,
        completion_text: Option<&str>,
    ) {
        let text = completion_text.unwrap_or(lint.name);
        let element = LookupElement::create(text)
            .with_presentable_text(lint.name)
            .with_icon(get_icon(lint))
            .to_rs_lookup_element(RsLookupElementProperties {
                element_kind: get_element_kind(lint),
                ..RsLookupElementProperties::default()
            });
        result.add_element(element);
    }

    /// The qualifier of `path` with a trailing `::`, e.g. `clippy::` for `clippy::foo`.
    fn get_path_prefix(&self, db: &RoverDb, path: &PsiNode<RsPath>) -> String {
        let Some(qualifier) = path.qualifier(db) else {
            return path
                .syntax_node(db)
                .coloncolon()
                .map(|token| token.text().to_owned())
                .unwrap_or_default();
        };
        let name = qualifier.reference_name(db).unwrap_or_default();
        format!("{}{name}::", self.get_path_prefix(db, &qualifier))
    }
}

/// The path enclosing the completion position, IntelliJ's `position.parentOfType<RsPath>()`.
pub(super) fn position_path(parameters: &CompletionParameters) -> Option<PsiNode<RsPath>> {
    parameters
        .position
        .parent()?
        .ancestors()
        .find_map(RsPath::cast)
        .map(PsiNode::new)
}

/// The pattern of the positions every lint completion provider completes at.
pub(super) fn lint_element_pattern() -> PsiPattern {
    psi_element()
        .with_parent(psi_element_of::<RsPath>())
        .inside(
            psi_element_of::<RsMetaItem>()
                .with_super_parent(2, RsPsiPattern::lint_attribute_meta_item()),
        )
}

fn get_icon(lint: &Lint) -> RsIcon {
    if lint.is_group {
        GROUP_ICON
    } else {
        RsIcons::ATTRIBUTE
    }
}

fn get_element_kind(lint: &Lint) -> ElementKind {
    if lint.is_group {
        ElementKind::LintGroup
    } else {
        ElementKind::Lint
    }
}
