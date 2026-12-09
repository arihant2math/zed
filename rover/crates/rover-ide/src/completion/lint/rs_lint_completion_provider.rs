//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/completion/lint/RsLintCompletionProvider.kt

use rover_base::icons::{RsIcon, RsIcons};
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::pattern::{ProcessingContext, PsiPattern};

use super::lint::Lint;
use crate::completion::ElementKind;
use crate::framework::completion::{CompletionParameters, CompletionResultSet};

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
        context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        todo!()
    }

    fn add_lint_to_completion(
        &self,
        result: &mut CompletionResultSet,
        lint: &Lint,
        completion_text: Option<&str>,
    ) {
        todo!()
    }

    /// The qualifier of `path` with a trailing `::`, e.g. `clippy::` for `clippy::foo`.
    fn get_path_prefix(&self, db: &RoverDb, path: &PsiNode<RsPath>) -> String {
        todo!()
    }
}

/// The pattern of the positions every lint completion provider completes at.
pub(super) fn lint_element_pattern() -> PsiPattern {
    todo!()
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
