//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/processors/RsTrailingCommaFormatProcessor.kt

use rover_base::text::TextRange;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::impl_::utils::CommaList;
use crate::formatter::settings::RsCodeStyleSettings;

/// Removes trailing commas in one-line lists and adds them in multi-line ones.
pub struct RsTrailingCommaFormatProcessor;

/// Tracks the range being reformatted while the processor edits the text inside of it.
struct PostFormatProcessorHelper {
    result_text_range: Option<TextRange>,
}

impl PostFormatProcessorHelper {
    fn new(range: Option<TextRange>) -> PostFormatProcessorHelper {
        PostFormatProcessorHelper {
            result_text_range: range,
        }
    }

    fn is_element_fully_in_range(&self, element: &SyntaxNode) -> bool {
        self.result_text_range
            .is_none_or(|range| range.contains_range(element.text_range()))
    }

    fn update_result_range(&mut self, old_text_length: u32, new_text_length: u32) {
        if let Some(range) = self.result_text_range {
            let delta = i64::from(new_text_length) - i64::from(old_text_length);
            self.result_text_range = Some(range.grown(delta));
        }
    }

    fn is_multiline(element: &SyntaxNode) -> bool {
        element.text().contains('\n')
    }
}

impl RsTrailingCommaFormatProcessor {
    /// Returns the edit that processes the whole subtree of `source`.
    pub fn process_element(&self, source: &SyntaxNode, settings: &RsCodeStyleSettings) -> TextEdit {
        todo!()
    }

    /// Returns the edit for `source` restricted to `range_to_reformat` and the range adjusted for it.
    pub fn process_text(
        &self,
        source: &SyntaxNode,
        range_to_reformat: TextRange,
        settings: &RsCodeStyleSettings,
    ) -> (TextRange, TextEdit) {
        todo!()
    }

    fn do_process(
        &self,
        source: &SyntaxNode,
        settings: &RsCodeStyleSettings,
        range: Option<TextRange>,
    ) -> (PostFormatProcessorHelper, TextEdit) {
        todo!()
    }
}

pub trait RsTrailingCommaFormatProcessorExt {
    /// Deletes the trailing comma in one-line blocks.
    fn remove_trailing_comma(&self, list: &SyntaxNode, editor: &mut SyntaxEditor) -> bool;

    fn add_trailing_comma_for_element(&self, list: &SyntaxNode, editor: &mut SyntaxEditor) -> bool;

    fn is_on_same_line_as_last_element(&self, list: &SyntaxNode, element: &SyntaxElement) -> bool;
}

impl RsTrailingCommaFormatProcessorExt for CommaList {
    fn remove_trailing_comma(&self, list: &SyntaxNode, editor: &mut SyntaxEditor) -> bool {
        todo!()
    }

    fn add_trailing_comma_for_element(&self, list: &SyntaxNode, editor: &mut SyntaxEditor) -> bool {
        todo!()
    }

    fn is_on_same_line_as_last_element(&self, list: &SyntaxNode, element: &SyntaxElement) -> bool {
        todo!()
    }
}
