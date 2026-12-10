//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/processors/RsTrailingCommaFormatProcessor.kt

use std::iter;

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlockFields, RsStructItem};
use rover_syntax::red::{SyntaxElement, SyntaxNode, WalkEvent};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::text_edit::TextEdit;

use crate::formatter::impl_::utils::CommaList;
use crate::formatter::processors::util::should_run_punctuation_processor;
use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::util::is_rustfmt_skipped;

/// Removes trailing commas in one-line lists and adds them in multi-line ones.
pub struct RsTrailingCommaFormatProcessor;

/// Tracks the range being reformatted while the processor edits the text inside of it.
struct PostFormatProcessorHelper {
    result_text_range: Option<TextRange>,
    /// The offsets in the original text of the edits made so far and their length deltas.
    edits: Vec<(TextSize, i64)>,
}

impl PostFormatProcessorHelper {
    fn new(range: Option<TextRange>) -> PostFormatProcessorHelper {
        PostFormatProcessorHelper {
            result_text_range: range,
            edits: Vec::new(),
        }
    }

    /// Elements are visited after their descendants, so all the edits made so far are located
    /// before the end of the element or inside of it.
    fn is_element_fully_in_range(&self, element: &SyntaxNode) -> bool {
        let Some(range) = self.result_text_range else {
            return true;
        };
        let element_range = element.text_range();
        let shift_before_start: i64 = self
            .edits
            .iter()
            .filter(|(offset, _)| *offset < element_range.start())
            .map(|(_, delta)| delta)
            .sum();
        let total_shift: i64 = self.edits.iter().map(|(_, delta)| delta).sum();
        let start = i64::from(element_range.start().raw()) + shift_before_start;
        let end = i64::from(element_range.end().raw()) + total_shift;
        i64::from(range.start().raw()) <= start && end <= i64::from(range.end().raw())
    }

    fn update_result_range(
        &mut self,
        offset: TextSize,
        old_text_length: u32,
        new_text_length: u32,
    ) {
        let delta = i64::from(new_text_length) - i64::from(old_text_length);
        self.edits.push((offset, delta));
        if let Some(range) = self.result_text_range {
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
        self.do_process(source, settings, None).1
    }

    /// Returns the edit for `source` restricted to `range_to_reformat` and the range adjusted for it.
    pub fn process_text(
        &self,
        source: &SyntaxNode,
        range_to_reformat: TextRange,
        settings: &RsCodeStyleSettings,
    ) -> (TextRange, TextEdit) {
        let (helper, edit) = self.do_process(source, settings, Some(range_to_reformat));
        (helper.result_text_range.unwrap_or(range_to_reformat), edit)
    }

    fn do_process(
        &self,
        source: &SyntaxNode,
        settings: &RsCodeStyleSettings,
        range: Option<TextRange>,
    ) -> (PostFormatProcessorHelper, TextEdit) {
        let mut helper = PostFormatProcessorHelper::new(range);
        if !should_run_punctuation_processor(settings) {
            return (helper, TextEdit::default());
        }

        let mut editor = SyntaxEditor::new(source.clone());
        for event in source.preorder() {
            let WalkEvent::Leave(element) = event else {
                continue;
            };
            if !helper.is_element_fully_in_range(&element) {
                continue;
            }
            let Some(comma_list) =
                SyntaxKind::from_raw(element.kind()).and_then(CommaList::for_element)
            else {
                continue;
            };
            if is_rustfmt_skipped(&element) {
                continue;
            }
            let offset = element.text_range().end();
            if comma_list.remove_trailing_comma(&element, &mut editor) {
                helper.update_result_range(offset, 1, 0);
            } else if comma_list.add_trailing_comma_for_element(&element, &mut editor) {
                helper.update_result_range(offset, 0, 1);
            }
        }

        (helper, editor.finish_text_edit())
    }
}

pub trait RsTrailingCommaFormatProcessorExt {
    /// Deletes the trailing comma in one-line blocks.
    fn remove_trailing_comma(&self, list: &SyntaxNode, editor: &mut SyntaxEditor) -> bool;

    fn add_trailing_comma_for_element(&self, list: &SyntaxNode, editor: &mut SyntaxEditor) -> bool;

    fn is_on_same_line_as_last_element(&self, list: &SyntaxNode, element: &SyntaxElement) -> bool;
}

impl CommaList {
    fn closing_brace_of(&self, list: &SyntaxNode) -> Option<SyntaxElement> {
        debug_assert_eq!(list.kind(), self.list.raw());
        list.last_child_or_token()
            .filter(|rbrace| rbrace.kind() == self.closing_brace.raw())
    }
}

impl RsTrailingCommaFormatProcessorExt for CommaList {
    fn remove_trailing_comma(&self, list: &SyntaxNode, editor: &mut SyntaxEditor) -> bool {
        if PostFormatProcessorHelper::is_multiline(list) {
            return false;
        }
        let Some(rbrace) = self.closing_brace_of(list) else {
            return false;
        };
        let Some(comma) = rbrace.get_prev_non_comment_sibling() else {
            return false;
        };
        if comma.kind() == SyntaxKind::COMMA.raw() {
            editor.delete(comma);
            true
        } else {
            false
        }
    }

    fn add_trailing_comma_for_element(&self, list: &SyntaxNode, editor: &mut SyntaxEditor) -> bool {
        if !PostFormatProcessorHelper::is_multiline(list) {
            return false;
        }
        let Some(rbrace) = self.closing_brace_of(list) else {
            return false;
        };

        let Some(last_element) = rbrace.get_prev_non_comment_sibling() else {
            return false;
        };
        if !self.is_element(&last_element) {
            return false;
        }

        let trailing_space_has_newline = iter::successors(
            last_element.next_sibling_or_token(),
            SyntaxElement::next_sibling_or_token,
        )
        .take_while(|it| *it != rbrace)
        .any(|it| it.text().contains('\n'));
        if !trailing_space_has_newline {
            return false;
        }

        let is_single_item = list
            .first_child_or_token()
            .and_then(|first| first.get_next_non_comment_sibling())
            .as_ref()
            == Some(&last_element);
        if is_single_item {
            // allow trailing comma only for struct block fields with a single item
            let in_struct = RsBlockFields::can_cast(list.kind())
                && list
                    .parent()
                    .is_some_and(|parent| RsStructItem::can_cast(parent.kind()));
            if !in_struct {
                return false;
            }
        }

        editor.insert_after(last_element, RsPsiFactory::new().create_comma());
        true
    }

    fn is_on_same_line_as_last_element(&self, list: &SyntaxNode, element: &SyntaxElement) -> bool {
        debug_assert!(self.is_element(element));
        let Some(rbrace) = self.closing_brace_of(list) else {
            return false;
        };
        let Some(last_element) = rbrace
            .get_prev_non_comment_sibling()
            .filter(|it| self.is_element(it))
        else {
            return false;
        };
        if *element == last_element {
            return true;
        }

        let (element_end, last_end) = (element.text_range().end(), last_element.text_range().end());
        let between = TextRange::new(element_end.min(last_end), element_end.max(last_end));
        let scope = if list.text_range().contains_range(between) {
            list.clone()
        } else {
            list.root()
        };
        !scope
            .descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .filter(|token| between.contains_range(token.text_range()))
            .any(|token| token.text().contains('\n'))
    }
}
