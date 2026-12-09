//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ApplySuggestionFix.kt

use std::hash::{Hash, Hasher};

use rover_base::bundle::RsBundle;
use rover_base::text::TextRange;
use rover_cargo::toolchain::impl_::rustc_message::Applicability;
use rover_syntax::red::SyntaxToken;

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
        todo!()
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
