//! Offsets and indentation in document text.

use rover_base::text::TextSize;

/// The spaces and tabs IntelliJ's `CharArrayUtil.shiftForward`/`shiftBackward` skip by default.
pub(crate) const BLANKS: &[u8] = b" \t";

/// The offset of the first byte at or after `offset` that is not one of `skipped`, the text
/// length if there is none, IntelliJ's `CharArrayUtil.shiftForward`.
pub(crate) fn shift_forward(text: &str, offset: usize, skipped: &[u8]) -> usize {
    let start = offset.min(text.len());
    start
        + text.as_bytes()[start..]
            .iter()
            .take_while(|byte| skipped.contains(byte))
            .count()
}

/// The offset of the last byte at or before `offset` that is not one of `skipped`, `None` if
/// there is none, IntelliJ's `CharArrayUtil.shiftBackward`.
pub(crate) fn shift_backward(text: &str, offset: usize, skipped: &[u8]) -> Option<usize> {
    text.as_bytes()[..(offset + 1).min(text.len())]
        .iter()
        .rposition(|byte| !skipped.contains(byte))
}

/// The byte offset `offset` of a document as a [`TextSize`].
pub(crate) fn text_size(offset: usize) -> TextSize {
    TextSize::try_from(offset).expect("invariant: documents are smaller than 4 GiB")
}

/// The spaces and tabs at the start of the line containing `offset`.
pub(crate) fn line_indent_at(text: &str, offset: usize) -> &str {
    let offset = offset.min(text.len());
    let line_start = text[..offset].rfind('\n').map_or(0, |newline| newline + 1);
    let line = &text[line_start..];
    &line[..line.len() - line.trim_start_matches([' ', '\t']).len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shifts_over_skipped_bytes() {
        let text = "a \t b\n";
        assert_eq!(shift_forward(text, 1, BLANKS), 4);
        assert_eq!(shift_forward(text, 5, b"\n"), 6);
        assert_eq!(shift_forward(text, 10, BLANKS), 6);
        assert_eq!(shift_backward(text, 3, BLANKS), Some(0));
        assert_eq!(shift_backward(" \t", 1, BLANKS), None);
        assert_eq!(shift_backward(text, 10, b"\n"), Some(4));
    }

    #[test]
    fn line_indent_stops_at_first_non_blank() {
        let text = "fn f() {\n \t let x;\n}";
        assert_eq!(line_indent_at(text, 12), " \t ");
        assert_eq!(line_indent_at(text, 10), " \t ");
        assert_eq!(line_indent_at(text, 0), "");
    }
}
