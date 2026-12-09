//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ApplySuggestionFix.kt

use std::hash::{Hash, Hasher};

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_cargo::toolchain::impl_::rustc_message::Applicability;
use rover_syntax::red::SyntaxToken;
use rover_syntax::text_edit::TextEdit;

use crate::framework::action::{ActionContext, LocalQuickFix};

/// Applies a replacement suggested by an external linter to the text from `start_element` to
/// `end_element`.
#[derive(Debug, Clone)]
pub struct ApplySuggestionFix {
    message: String,
    replacement: String,
    pub applicability: Applicability,
    start_element: SyntaxToken,
    end_element: SyntaxToken,
    pub text_range: TextRange,
}

impl ApplySuggestionFix {
    pub fn new(
        message: String,
        replacement: String,
        applicability: Applicability,
        start_element: SyntaxToken,
        end_element: SyntaxToken,
        text_range: TextRange,
    ) -> ApplySuggestionFix {
        ApplySuggestionFix {
            message,
            replacement,
            applicability,
            start_element,
            end_element,
            text_range,
        }
    }
}

impl LocalQuickFix for ApplySuggestionFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.external.linter", &[&self.message])
    }

    fn family_name(&self) -> String {
        RsBundle::message(
            "intention.family.name.apply.suggested.replacement.made.by.external.linter",
            &[],
        )
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let range = TextRange::new(
            self.start_element.text_range().start(),
            self.end_element.text_range().end(),
        );
        let result = match (ctx.editor.as_deref_mut(), self.start_element.file_id()) {
            (Some(editor), file_id) if file_id.is_none_or(|it| it == editor.file_id()) => {
                editor.replace_string(range, &self.replacement)
            }
            (_, Some(file_id)) => ctx
                .transaction
                .add_file_edit(file_id, TextEdit::replace(range, self.replacement.clone())),
            (_, None) => return,
        };
        if let Err(error) = result {
            tracing::error!("cannot apply the suggestion of the external linter: {error}");
        }
    }
}

impl PartialEq for ApplySuggestionFix {
    fn eq(&self, other: &ApplySuggestionFix) -> bool {
        self.message == other.message
            && self.replacement == other.replacement
            && self.start_element == other.start_element
            && self.end_element == other.end_element
    }
}

impl Eq for ApplySuggestionFix {}

impl Hash for ApplySuggestionFix {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.message.hash(state);
        self.replacement.hash(state);
        self.start_element.hash(state);
        self.end_element.hash(state);
    }
}
