//! The `EditorSelectWord` action, IntelliJ's `SelectWordHandler`: extends the selection to the
//! smallest range of the word selection handlers that strictly contains it.

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_ide::framework::{Editor, find_element_at};
use rover_ide::word_selection::SelectWordUtil;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_test_harness::hooks::{HookError, HookResult};

/// `SelectWordHandler.doExecute` for the caret of `editor`. Without a range to select the
/// selection is left alone, like the handler without an original handler.
pub fn select_word(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map_err(|error| HookError::Failed(format!("cannot commit the editor: {error}")))?;
    if let Some(range) = do_select_word(db, editor) {
        editor.set_selection(range.start(), range.end());
    }
    Ok(())
}

fn do_select_word(db: &RoverDb, editor: &Editor) -> Option<TextRange> {
    let root = db.rust_syntax(editor.file_id())?;
    let text = editor.text();
    let caret = editor.caret_offset();
    let selection = editor
        .selection_range()
        .unwrap_or_else(|| TextRange::empty(caret));
    let mut caret_offset = adjust_caret_offset(text, caret, selection);

    let mut element = element_at(&root, text, caret_offset)?;
    if is_whitespace(&element)
        && caret_offset > TextSize::ZERO
        && let Some(another) = element_at(&root, text, caret_offset - TextSize::new(1))
        && !is_whitespace(&another)
    {
        element = another;
    }

    if !(is_whitespace(&element)
        && can_whitespace_be_expanded(&element, caret_offset, editor.selection_range()))
    {
        while is_whitespace(&element) || is_empty_or_spaces(&element.text()) {
            while element.next_sibling_or_token().is_none() {
                let parent = element.parent()?;
                let is_last_child = last_child(&parent).as_ref() == Some(&element);
                element = parent.into();
                if !is_last_child {
                    break;
                }
            }
            if element.parent().is_none() {
                return None;
            }
            element = element.next_sibling_or_token()?;
            caret_offset = element.text_range().start();
        }
    }

    let mut minimum = TextRange::up_to(TextSize::of(text));
    SelectWordUtil::process_ranges(db, &element, text, caret_offset, &mut |range| {
        if range.contains_range(selection) && range != selection && minimum.contains_range(range) {
            minimum = range;
            true
        } else {
            false
        }
    });
    Some(minimum)
}

/// `SelectWordHandler.findElementAt`: the leaf at `offset`, the one before the caret at the end
/// of the file.
fn element_at(root: &SyntaxNode, text: &str, offset: TextSize) -> Option<SyntaxElement> {
    let offset = if offset > TextSize::ZERO && offset == TextSize::of(text) {
        prev_offset(text, offset)
    } else {
        offset
    };
    find_element_at(root, offset).map(SyntaxElement::Token)
}

/// The last of `PsiElement.getChildren()`: the last child of a file, the last composite child
/// of any other element.
fn last_child(parent: &SyntaxNode) -> Option<SyntaxElement> {
    if parent.parent().is_none() {
        parent.last_child_or_token()
    } else {
        parent.last_child().map(SyntaxElement::Node)
    }
}

fn is_whitespace(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw()
}

/// `StringUtil.isEmptyOrSpaces`.
fn is_empty_or_spaces(text: &str) -> bool {
    text.chars().all(|c| c <= ' ')
}

fn is_java_identifier_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

fn char_at(text: &str, offset: TextSize) -> Option<char> {
    text.get(usize::from(offset)..)?.chars().next()
}

fn char_before(text: &str, offset: TextSize) -> Option<char> {
    text.get(..usize::from(offset))?.chars().next_back()
}

fn prev_offset(text: &str, offset: TextSize) -> TextSize {
    char_before(text, offset).map_or(offset, |c| offset - TextSize::new(c.len_utf8() as u32))
}

/// `SelectWordHandler.adjustCaretOffset`: a caret right after a word or a selection selects
/// from the character before it.
fn adjust_caret_offset(text: &str, caret: TextSize, selection: TextRange) -> TextSize {
    let Some(prev) = char_before(text, caret) else {
        return caret;
    };
    let next = char_at(text, caret);
    if next.is_some_and(|c| !is_java_identifier_part(c)) && is_java_identifier_part(prev) {
        return prev_offset(text, caret);
    }
    if next.is_none_or(char::is_whitespace) && !prev.is_whitespace() {
        return prev_offset(text, caret);
    }
    if selection.end() == caret && selection.start() < caret {
        return prev_offset(text, caret);
    }
    caret
}

/// `SelectWordUtil.canWhiteSpaceBeExpanded` with `editor.selection.expand-whitespaces` on.
fn can_whitespace_be_expanded(
    whitespace: &SyntaxElement,
    cursor: TextSize,
    selection: Option<TextRange>,
) -> bool {
    if selection.is_some_and(|it| !whitespace.text_range().contains_range(it)) {
        return false;
    }
    let start = selection.map_or(cursor, |it| it.start());
    if char_before_in(whitespace, start).is_some_and(is_expandable_whitespace) {
        return true;
    }
    let end = selection.map_or(cursor, |it| it.end());
    let before_end = char_before_in(whitespace, end);
    let after_end = char_before_in(whitespace, end + TextSize::new(1));
    if after_end.is_some_and(is_expandable_whitespace) {
        return true;
    }
    before_end.is_some_and(is_expandable_whitespace) && after_end.is_some_and(char::is_whitespace)
}

/// `SelectWordUtil.getCharBeforeCursorInPsiElement`.
fn char_before_in(element: &SyntaxElement, offset: TextSize) -> Option<char> {
    let start = element.text_range().start();
    if offset <= start {
        return None;
    }
    let index = usize::from(offset - start) - 1;
    element.text().get(index..)?.chars().next()
}

/// `SelectWordUtil.isExpandableWhiteSpace`.
fn is_expandable_whitespace(c: char) -> bool {
    c == ' ' || c == '\t'
}
