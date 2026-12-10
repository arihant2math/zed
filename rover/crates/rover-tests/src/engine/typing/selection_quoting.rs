//! `SelectionQuotingTypedHandler`, the platform's typed handler delegate that surrounds the
//! selection with a typed bracket or quote instead of replacing it, and changes the quotes of a
//! literal when one of them is selected and another quote is typed.

use rover_base::text::{TextRange, TextSize};
use rover_ide::formatter::code_style_manager::reformat_editor;
use rover_ide::framework::{Editor, find_element_at};
use rover_syntax::parser::{STRING_LITERAL_ELEMENTS, parse_file};
use rover_syntax::token_type::RS_COMMENTS;
use rover_test_harness::hooks::HookResult;

use super::{code_style_settings, edit_failed, failed};

/// `CodeInsightSettings.AUTOINSERT_PAIR_QUOTE`, on by default.
const AUTOINSERT_PAIR_QUOTE: bool = true;

/// `CodeInsightSettings.SURROUND_SELECTION_ON_QUOTE_TYPED`, on by default.
const SURROUND_SELECTION_ON_QUOTE_TYPED: bool = true;

/// `beforeSelectionRemoved`: whether typing `c` was handled with the selection of `editor`
/// (`Result.STOP`), otherwise the selection is replaced by `c` as usual.
pub(super) fn before_selection_removed(editor: &mut Editor, c: char) -> HookResult<bool> {
    let Some(selection) = editor.selection_range() else {
        return Ok(false);
    };
    let selected_text = editor.text()[selection].to_owned();
    if AUTOINSERT_PAIR_QUOTE && is_quote(c) {
        let mut chars = selected_text.chars();
        if let (Some(selected_char), None) = (chars.next(), chars.next())
            && is_quote(selected_char)
            && selected_char != c
            && replace_quotes_by_selected(editor, c, selection, selected_char)?
        {
            return Ok(true);
        }
    }
    if SURROUND_SELECTION_ON_QUOTE_TYPED && is_delimiter(c) {
        if is_replace_in_comparison_operation(editor, selection.start(), &selected_text, c) {
            return Ok(false);
        }
        surround_selection(editor, c, selection, &selected_text)?;
        return Ok(true);
    }
    Ok(false)
}

/// Replaces the selection with `c`, the selected text and the delimiter matching `c`, keeping
/// the selected text selected. A selection already surrounded by a similar pair of delimiters
/// loses them.
fn surround_selection(
    editor: &mut Editor,
    c: char,
    selection: TextRange,
    selected_text: &str,
) -> HookResult<()> {
    let mut inner = selected_text;
    if let (Some(first), Some(last)) = (inner.chars().next(), inner.chars().next_back())
        && inner.len() > first.len_utf8()
        && is_similar_delimiters(first, c)
        && last == matching_delimiter(first)
        && (is_quote(first) || first != c)
        && inner[first.len_utf8()..].find(last) == Some(inner.len() - first.len_utf8() - 1)
    {
        inner = &inner[first.len_utf8()..inner.len() - last.len_utf8()];
    }
    let new_text = format!("{c}{inner}{}", matching_delimiter(c));
    let ltr_selection = editor.caret_offset() != selection.start();
    editor.remove_selection();
    editor
        .replace_string(selection, &new_text)
        .map_err(edit_failed)?;

    let start_offset = selection.start() + TextSize::new(c.len_utf8() as u32);
    let end_offset = selection.start() + TextSize::of(new_text.as_str()) - TextSize::new(1);
    let length = editor.document().len();
    if end_offset > length {
        return Ok(());
    }
    editor.set_selection(start_offset, end_offset);
    editor.move_caret_to_offset(if ltr_selection {
        end_offset
    } else {
        start_offset
    });
    if c == '{' {
        let reformat_start = start_offset - TextSize::new(1);
        let reformat_end = if length > end_offset {
            end_offset + TextSize::new(1)
        } else {
            end_offset
        };
        reformat_editor(
            editor,
            Some(TextRange::new(reformat_start, reformat_end)),
            &code_style_settings(),
        )
        .map_err(|error| failed(format!("cannot reformat: {error}")))?;
    }
    Ok(())
}

/// Typing `<` or `>` over a selected comparison operator outside of comments and string
/// literals replaces it.
fn is_replace_in_comparison_operation(
    editor: &Editor,
    offset: TextSize,
    selected_text: &str,
    c: char,
) -> bool {
    if !matches!(c, '<' | '>')
        || selected_text.len() > 3
        || !selected_text
            .chars()
            .all(|it| matches!(it, '>' | '<' | '=' | '!'))
    {
        return false;
    }
    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    !find_element_at(&root, offset).is_some_and(|token| {
        RS_COMMENTS.contains(token.kind()) || STRING_LITERAL_ELEMENTS.contains(token.kind())
    })
}

/// The offsets in `text` of the quotes `selected` and `typed`, with whether they are escaped.
fn quotes_inside(text: &str, selected: char, typed: char) -> Vec<(usize, bool)> {
    let mut result = Vec::new();
    let mut escaped = false;
    for (offset, c) in text.char_indices() {
        if escaped {
            if c == selected || c == typed {
                result.push((offset, true));
            }
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == selected || c == typed {
            result.push((offset, false));
        }
    }
    result
}

/// Replaces the selected quote `selected_char` and the quote at the other end of the innermost
/// element it delimits with the typed quote `typed`. In a literal token, the quotes inside are
/// escaped for the new quotes; in a larger element, only one without such quotes is changed.
fn replace_quotes_by_selected(
    editor: &mut Editor,
    typed: char,
    selection: TextRange,
    selected_char: char,
) -> HookResult<bool> {
    let one = TextSize::new(1);
    let selection_start = selection.start();
    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    let Some(leaf) = find_element_at(&root, selection_start) else {
        return Ok(false);
    };
    let ranges = std::iter::once(leaf.text_range())
        .chain(leaf.parent_ancestors().map(|node| node.text_range()));
    for (index, range) in ranges.enumerate() {
        if range.len() < TextSize::new(2)
            || selection_start != range.start() && range.end() != selection_start + one
        {
            continue;
        }
        let matching_offset = if selection_start == range.start() {
            range.end() - one
        } else {
            range.start()
        };
        let matching_char = editor.text()[usize::from(matching_offset)..].chars().next();
        if matching_char != Some(selected_char) {
            continue;
        }
        let handle_escaping = index == 0;
        let inner = TextRange::new(range.start() + one, range.end() - one);
        let body = editor.text()[inner].to_owned();
        let quotes = quotes_inside(&body, selected_char, typed);
        if !handle_escaping && !quotes.is_empty() {
            continue;
        }
        let typed_text = typed.to_string();
        editor
            .replace_string(TextRange::at(range.start(), one), &typed_text)
            .map_err(edit_failed)?;
        editor
            .replace_string(TextRange::at(range.end() - one, one), &typed_text)
            .map_err(edit_failed)?;
        let mut caret = selection.end();
        if handle_escaping && !quotes.is_empty() {
            let new_body = escape_quotes(&body, &quotes, selected_char, typed);
            editor
                .replace_string(inner, &new_body)
                .map_err(edit_failed)?;
            if selection_start != range.start() {
                caret = caret + TextSize::of(new_body.as_str()) - TextSize::of(body.as_str());
            }
        }
        editor.move_caret_to_offset(caret);
        editor.remove_selection();
        return Ok(true);
    }
    Ok(false)
}

/// `body` with the unescaped quotes `typed` escaped and the escaped quotes `selected`
/// unescaped.
fn escape_quotes(body: &str, quotes: &[(usize, bool)], selected: char, typed: char) -> String {
    let mut new_body = String::with_capacity(body.len() + quotes.len());
    let mut last = 0;
    for &(offset, escaped) in quotes {
        let quote = char::from(body.as_bytes()[offset]);
        if quote == typed && !escaped {
            new_body.push_str(&body[last..offset]);
            new_body.push('\\');
            last = offset;
        } else if quote == selected && escaped {
            new_body.push_str(&body[last..offset - 1]);
            last = offset;
        }
    }
    new_body.push_str(&body[last..]);
    new_body
}

fn matching_delimiter(c: char) -> char {
    match c {
        '(' => ')',
        '[' => ']',
        '{' => '}',
        '<' => '>',
        _ => c,
    }
}

fn is_delimiter(c: char) -> bool {
    is_bracket(c) || is_quote(c)
}

fn is_bracket(c: char) -> bool {
    matches!(c, '(' | '{' | '[' | '<')
}

fn is_quote(c: char) -> bool {
    matches!(c, '"' | '\'' | '`')
}

fn is_similar_delimiters(c1: char, c2: char) -> bool {
    is_bracket(c1) && is_bracket(c2) || is_quote(c1) && is_quote(c2)
}
