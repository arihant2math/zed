//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/injected/RsMacroCallManipulator.kt

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsMacroCall;
use rover_syntax::text_edit::TextEdit;

use crate::injected::ElementManipulator;
use crate::psi::element::{PsiElement as _, PsiNode};
use crate::psi::ext::RsMacroCallExt as _;
use crate::psi::rs_psi_factory::RsPsiFactory;

#[derive(Debug, Clone, Copy, Default)]
pub struct RsMacroCallManipulator;

impl ElementManipulator<RsMacroCall> for RsMacroCallManipulator {
    fn handle_content_change(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsMacroCall>,
        range: TextRange,
        new_content: &str,
    ) -> Option<TextEdit> {
        let old_text = element.text(db);
        let new_text = format!(
            "{}{new_content}{}",
            &old_text[..usize::from(range.start())],
            &old_text[usize::from(range.end())..]
        );

        let file = RsPsiFactory::new().create_file(&new_text);
        let new_call = file.psi_node().syntax(db).first_child()?;
        if new_call.kind() != SyntaxKind::MACRO_CALL.raw() {
            return None;
        }
        Some(TextEdit::replace(element.text_range(), new_text))
    }

    /// Used in "Inject language or reference" intention action to find a text range for injection.
    fn get_range_in_element(&self, db: &RoverDb, element: &PsiNode<RsMacroCall>) -> TextRange {
        let default_range = TextRange::up_to(TextSize::of(&element.text(db)));
        let Some(body_text_range) = element
            .body_text_range(db)
            .map(|range| range.shift_left(element.text_range().start()))
        else {
            return default_range;
        };
        let Some(macro_body) = element.macro_body(db) else {
            return body_text_range;
        };
        let body = macro_body.as_bytes();

        let mut trimmed_start = body_text_range.start();
        let mut trimmed_end = body_text_range.end();

        // Trim start
        let first_non_space_index = shift_forward(body, 0, b" \t");
        if body.get(first_non_space_index) == Some(&b'\n') {
            trimmed_start = body_text_range.start() + offset(first_non_space_index + 1);
        }

        // Trim end
        let last_non_space_index = shift_backward(body, first_non_space_index, b" \t");
        if let Some(index) = last_non_space_index
            && index > first_non_space_index
            && body[index] == b'\n'
        {
            trimmed_end = body_text_range.end() - offset(body.len() - index) + offset(1);
        }

        if trimmed_start < trimmed_end {
            TextRange::new(trimmed_start, trimmed_end)
        } else {
            body_text_range
        }
    }
}

fn offset(value: usize) -> TextSize {
    TextSize::new(u32::try_from(value).expect("invariant: text offsets fit in u32"))
}

/// The first index in `text[start..]` of a byte not in `chars`, `text.len()` if there is none.
fn shift_forward(text: &[u8], start: usize, chars: &[u8]) -> usize {
    text[start..]
        .iter()
        .position(|byte| !chars.contains(byte))
        .map_or(text.len(), |index| start + index)
}

/// The last index in `text[min_offset..]` of a byte not in `chars`; `None` if there is none.
fn shift_backward(text: &[u8], min_offset: usize, chars: &[u8]) -> Option<usize> {
    let tail = text.get(min_offset..)?;
    tail.iter()
        .rposition(|byte| !chars.contains(byte))
        .map(|index| min_offset + index)
}
