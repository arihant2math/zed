//! Typing, the way `myFixture.type` drives the IntelliJ platform: `TypedHandler` with its paired
//! brace and quote handling, and `EnterHandler` with the Enter handler delegates and the smart
//! indent, running the Rust typed and Enter handlers in the order of their registration.

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_ide::formatter::code_style_manager::reformat_editor;
use rover_ide::formatter::settings::RsCodeStyleSettings;
use rover_ide::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use rover_ide::framework::{
    Block, CommonCodeStyleSettings, Editor, FormattingModel, IndentData, IndentOptions,
    find_element_at, format_ranges,
};
use rover_ide::typing::{
    EnterHandlerResult, HighlighterIterator, RsAngleBraceBackspaceHandler,
    RsAngleBraceTypedHandler, RsBraceMatcher, RsEnableableBackspaceHandlerDelegate,
    RsEnterInLineCommentHandler, RsEnterInStringLiteralHandler, RsQuoteHandler,
    RsRawLiteralHashesDeleter, RsRawLiteralHashesInserter, RsTypedHandler, TypedHandlerResult,
};
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsImplItem;
use rover_syntax::parser::parse_file;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_test_harness::hooks::{HookError, HookResult};

mod selection_quoting;

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

fn commit(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map(drop)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))
}

fn edit_failed(error: impl std::fmt::Display) -> HookError {
    failed(format!("cannot edit the document: {error}"))
}

/// The code style of Rust files, with the defaults of `RsLanguageCodeStyleSettingsProvider`.
fn code_style_settings() -> CodeStyleSettings {
    let mut common = CommonCodeStyleSettings {
        right_margin: 100,
        ..CommonCodeStyleSettings::default()
    };
    common.indent_options.continuation_indent_size = common.indent_options.indent_size;
    CodeStyleSettings::new(common, RsCodeStyleSettings::default())
}

fn size(offset: usize) -> TextSize {
    TextSize::new(offset as u32)
}

fn range(start: usize, end: usize) -> TextRange {
    TextRange::new(size(start), size(end))
}

/// `CharArrayUtil.shiftForward`: the first offset from `offset` on whose char is not in `chars`.
fn shift_forward(text: &str, offset: usize, chars: &[u8]) -> usize {
    let bytes = text.as_bytes();
    let mut offset = offset;
    while offset < bytes.len() && chars.contains(&bytes[offset]) {
        offset += 1;
    }
    offset
}

/// `CharArrayUtil.shiftBackward`: the last offset up to `offset` whose char is not in `chars`, or
/// `-1`.
fn shift_backward(text: &str, offset: isize, chars: &[u8]) -> isize {
    let bytes = text.as_bytes();
    if offset >= bytes.len() as isize {
        return offset;
    }
    let mut offset = offset;
    while offset >= 0 && chars.contains(&bytes[offset as usize]) {
        offset -= 1;
    }
    offset
}

/// `CharArrayUtil.shiftForwardUntil`: the first offset from `offset` on whose char is in
/// `chars`, or the end of the text.
fn shift_forward_until(text: &str, offset: usize, chars: &[u8]) -> usize {
    let bytes = text.as_bytes();
    let mut offset = offset;
    while offset < bytes.len() && !chars.contains(&bytes[offset]) {
        offset += 1;
    }
    offset
}

/// `CharArrayUtil.shiftBackwardUntil`: the last offset up to `offset` whose char is in `chars`,
/// or `-1`.
fn shift_backward_until(text: &str, offset: isize, chars: &[u8]) -> isize {
    let bytes = text.as_bytes();
    if offset >= bytes.len() as isize {
        return offset;
    }
    let mut offset = offset;
    while offset >= 0 && !chars.contains(&bytes[offset as usize]) {
        offset -= 1;
    }
    offset
}

fn line_start(text: &str, offset: usize) -> usize {
    (shift_backward_until(text, offset as isize - 1, b"\n") + 1) as usize
}

/// `DocumentUtil.isAtLineEnd`.
fn is_at_line_end(text: &str, offset: usize) -> bool {
    text.as_bytes().get(offset).is_none_or(|&b| b == b'\n')
}

fn char_at(text: &str, offset: usize) -> Option<char> {
    text.get(offset..).and_then(|rest| rest.chars().next())
}

/// `Character.isUnicodeIdentifierPart`.
fn is_identifier_part(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `EditorModificationUtilEx.deleteSelectedText`.
fn delete_selected_text(editor: &mut Editor) -> HookResult<()> {
    if let Some(selection) = editor.selection_range() {
        editor.remove_selection();
        editor.delete_string(selection).map_err(edit_failed)?;
        editor.move_caret_to_offset(selection.start());
    }
    Ok(())
}

/// `EditorModificationUtilEx.insertStringAtCaret`, moving the caret after the inserted text.
fn insert_string_at_caret(editor: &mut Editor, text: &str) -> HookResult<()> {
    let caret = editor.caret_offset();
    editor.insert_string(caret, text).map_err(edit_failed)?;
    editor.move_caret_to_offset(caret + TextSize::of(text));
    Ok(())
}

/// `CodeInsightTestFixture.type`: types every char of `text` at the caret, Enter for a line
/// break, Backspace for `\u{8}`, and for a tab the next template variable in a live template,
/// the expansion of a live or postfix template after its key, or else `EditorTab`.
pub fn type_text(db: &RoverDb, editor: &mut Editor, text: &str) -> HookResult<()> {
    if RsFile::from_file_id(db, editor.file_id()).is_none() {
        return Err(HookError::Unsupported(
            "typing is only supported in Rust files".to_owned(),
        ));
    }
    for c in text.chars() {
        commit(db, editor)?;
        super::tab_out::track_changes(db, editor, |editor| type_one(db, editor, c))?;
    }
    commit(db, editor)
}

fn type_one(db: &RoverDb, editor: &mut Editor, c: char) -> HookResult<()> {
    match c {
        '\t' if editor.template_state().is_some() => {
            editor.template_next_tab();
            return Ok(());
        }
        '\t' if super::live_templates::expand_by_tab(db, editor)? => return Ok(()),
        '\n' => enter(db, editor)?,
        '\u{8}' => backspace(db, editor)?,
        '\t' => tab(editor)?,
        _ => type_char(db, editor, c)?,
    }
    update_template_mirrors(editor)
}

/// `TabAction`: replaces the selection with the indent up to the next indent stop.
fn tab(editor: &mut Editor) -> HookResult<()> {
    let settings = code_style_settings();
    let options = &settings.common_settings().indent_options;
    let text = editor.text();
    let offset = usize::from(
        editor
            .selection_range()
            .map_or(editor.caret_offset(), |selection| selection.start()),
    );
    let column = indent_width(
        &text[line_start(text, offset)..offset],
        options.tab_size.max(1) as usize,
    );
    let indent = if options.use_tab_character {
        "\t".to_owned()
    } else {
        let indent_size = options.indent_size as usize;
        " ".repeat(indent_size - column % indent_size.max(1))
    };
    delete_selected_text(editor)?;
    insert_string_at_caret(editor, &indent)
}

/// `TemplateState` follows the document: an empty typing at the caret makes the editor copy
/// the edited template variable into its mirrors.
fn update_template_mirrors(editor: &mut Editor) -> HookResult<()> {
    if editor.template_state().is_none() || editor.selection_range().is_some() {
        return Ok(());
    }
    editor.type_text("").map_err(edit_failed)
}

/// `TypedHandler.execute` for one char with the platform's `SelectionQuotingTypedHandler` and
/// the Rust typed handler delegates (`RsRawLiteralHashesInserter`, `RsAngleBraceTypedHandler`,
/// `RsTypedHandler`).
fn type_char(db: &RoverDb, editor: &mut Editor, c: char) -> HookResult<()> {
    if selection_quoting::before_selection_removed(editor, c)? {
        return Ok(());
    }
    delete_selected_text(editor)?;
    let mut angle_brace_handler = RsAngleBraceTypedHandler::default();

    let before_char_typed = match RsRawLiteralHashesInserter.before_char_typed(db, c, editor) {
        TypedHandlerResult::Continue => angle_brace_handler.before_char_typed(db, c, editor),
        result => result,
    };
    if before_char_typed == TypedHandlerResult::Stop {
        return Ok(());
    }
    if before_paren_typed(editor, c) || before_quote_typed(db, editor, c)? {
        return Ok(());
    }
    insert_string_at_caret(editor, c.encode_utf8(&mut [0; 4]))?;
    after_paren_typed(db, editor, c)?;

    if angle_brace_handler.char_typed(db, c, editor) == TypedHandlerResult::Stop {
        return Ok(());
    }
    commit(db, editor)?;
    if RsTypedHandler.char_typed(db, c, editor) == TypedHandlerResult::Stop {
        return Ok(());
    }
    match c {
        '{' | '(' => indent_brace(db, editor, c),
        _ => Ok(()),
    }
}

fn is_brace_kind(kind: SyntaxKind) -> bool {
    RsBraceMatcher::new()
        .pairs()
        .iter()
        .any(|pair| pair.left_brace_type == kind || pair.right_brace_type == kind)
}

/// `BraceMatchingUtil.findLeftOrRightParenth`: walking from the iterator towards the right if
/// `searching_for_right` (the left otherwise), the offset of the unmatched brace of type
/// `target`, the outermost one unless `stop_on_first_finished_group`.
fn find_paren(
    iterator: &mut HighlighterIterator<'_>,
    target: SyntaxKind,
    text: &str,
    searching_for_right: bool,
    stop_on_first_finished_group: bool,
) -> Option<TextSize> {
    let matcher = RsBraceMatcher::new();
    let is_brace = |iterator: &mut HighlighterIterator<'_>, right: bool| {
        if right {
            matcher.is_r_brace_token(iterator, text)
        } else {
            matcher.is_l_brace_token(iterator, text)
        }
    };
    let mut last_brace_offset = None;
    let mut brace_stack = Vec::new();
    while !iterator.at_end() {
        let kind = iterator.syntax_kind();
        if is_brace(iterator, searching_for_right) {
            match brace_stack.pop() {
                None => {
                    if kind != Some(target) {
                        break;
                    }
                    last_brace_offset = Some(iterator.start());
                    if stop_on_first_finished_group {
                        break;
                    }
                }
                Some(top) => {
                    if !kind.is_some_and(|kind| matcher.is_pair_braces(kind, top)) {
                        break;
                    }
                }
            }
        } else if is_brace(iterator, !searching_for_right)
            && let Some(kind) = kind
        {
            brace_stack.push(kind);
        }
        if searching_for_right {
            iterator.advance();
        } else {
            iterator.retreat();
        }
    }
    last_brace_offset
}

/// `BraceMatchingUtil.getMatchedBraceOffset`: the offset of the brace matching the brace at
/// the caret, if it is matched.
pub fn matched_brace_offset(editor: &Editor, forward: bool) -> Option<TextSize> {
    let text = editor.text();
    let mut iterator = HighlighterIterator::new(text, editor.caret_offset());
    match_brace(&mut iterator, text, forward).then(|| iterator.start())
}

/// `BraceMatchingUtil.matchBrace` in the strict mode: whether the brace at the iterator has a
/// matching brace in the direction `forward`.
fn match_brace(iterator: &mut HighlighterIterator<'_>, text: &str, forward: bool) -> bool {
    let matcher = RsBraceMatcher::new();
    let is_brace = |iterator: &mut HighlighterIterator<'_>, right: bool| {
        if right {
            matcher.is_r_brace_token(iterator, text)
        } else {
            matcher.is_l_brace_token(iterator, text)
        }
    };
    let Some(brace) = iterator.syntax_kind().filter(|&kind| is_brace_kind(kind)) else {
        return false;
    };
    let mut brace_stack = vec![brace];
    loop {
        if forward {
            iterator.advance();
        } else {
            iterator.retreat();
        }
        if iterator.at_end() {
            return false;
        }
        let Some(kind) = iterator.syntax_kind().filter(|&kind| is_brace_kind(kind)) else {
            continue;
        };
        if is_brace(iterator, !forward) {
            brace_stack.push(kind);
        } else if is_brace(iterator, forward) {
            let Some(top) = brace_stack.pop() else {
                return false;
            };
            if !matcher.is_pair_braces(top, kind) {
                return false;
            }
            if brace_stack.is_empty() {
                return true;
            }
        }
    }
}

/// `TypedParenImpl.beforeRParenTyped`: typing a right brace over a matched right brace moves
/// the caret over it.
fn before_paren_typed(editor: &mut Editor, c: char) -> bool {
    if !matches!(c, ')' | ']' | '}') {
        return false;
    }
    let matcher = RsBraceMatcher::new();
    let text = editor.text();
    let offset = editor.caret_offset();
    if usize::from(offset) == text.len() {
        return false;
    }
    let mut iterator = HighlighterIterator::new(text, offset);
    if iterator.at_end()
        || iterator.range().len() != TextSize::new(1)
        || char_at(text, usize::from(iterator.start())) != Some(c)
        || !matcher.is_r_brace_token(&mut iterator, text)
    {
        return false;
    }
    let Some(lparen_type) = iterator
        .syntax_kind()
        .and_then(|kind| matcher.get_opposite_brace_token_type(kind))
    else {
        return false;
    };
    iterator.retreat();
    let Some(lparen_offset) = find_paren(&mut iterator, lparen_type, text, false, false) else {
        return false;
    };
    let mut iterator = HighlighterIterator::new(text, lparen_offset);
    if !match_brace(&mut iterator, text, true) {
        return false;
    }
    editor.move_caret_relatively(1);
    true
}

/// `TypedParenImpl.afterParenTyped`.
fn after_paren_typed(db: &RoverDb, editor: &mut Editor, c: char) -> HookResult<()> {
    match c {
        '(' | '[' | '{' => after_lparen_typed(db, editor, c),
        '}' | ')' => indent_brace(db, editor, c),
        _ => Ok(()),
    }
}

/// `TypedParenImpl.afterLParenTyped`: inserts the closing brace of an unmatched left brace.
fn after_lparen_typed(db: &RoverDb, editor: &mut Editor, lparen: char) -> HookResult<()> {
    let matcher = RsBraceMatcher::new();
    let text = editor.text();
    let offset = editor.caret_offset();
    let mut iterator = HighlighterIterator::new(text, offset);
    if usize::from(offset) != text.len() {
        iterator.retreat();
    }
    let Some(brace_type) = iterator.syntax_kind() else {
        return Ok(());
    };
    if !matcher.is_l_brace_token(&mut iterator, text) {
        return Ok(());
    }
    iterator.advance();
    if !iterator.at_end()
        && !matcher.is_paired_braces_allowed_before_type(brace_type, iterator.syntax_kind())
    {
        return Ok(());
    }
    iterator.retreat();
    let lparen_offset =
        find_paren(&mut iterator, brace_type, text, false, false).unwrap_or(TextSize::ZERO);
    let mut iterator = HighlighterIterator::new(text, lparen_offset);
    if match_brace(&mut iterator, text, true) {
        return Ok(());
    }
    let closing = match lparen {
        '(' => ")",
        '[' => "]",
        _ => "}",
    };
    editor.insert_string(offset, closing).map_err(edit_failed)?;
    super::tab_out::register_empty_scope(db, editor, offset);
    Ok(())
}

/// `TypedParenImpl.indentBrace`: reindents a brace typed at the start of a line, reformatting
/// the whole block of a closing structural brace.
fn indent_brace(db: &RoverDb, editor: &mut Editor, brace: char) -> HookResult<()> {
    let matcher = RsBraceMatcher::new();
    let text = editor.text();
    let Some(offset) = usize::from(editor.caret_offset()).checked_sub(1) else {
        return Ok(());
    };
    if char_at(text, offset) != Some(brace) {
        return Ok(());
    }
    let space_start = shift_backward(text, offset as isize - 1, b" \t");
    if space_start >= 0 && !matches!(text.as_bytes()[space_start as usize], b'\n' | b'\r') {
        return Ok(());
    }
    let mut iterator = HighlighterIterator::new(text, size(offset));
    let r_brace_token = matcher.is_r_brace_token(&mut iterator, text);
    let is_brace = matcher.is_l_brace_token(&mut iterator, text) || r_brace_token;
    let mut l_brace_offset = None;
    if r_brace_token
        && matcher.is_structural_brace(&iterator, text)
        && offset > 0
        && let Some(opposite) = iterator
            .syntax_kind()
            .and_then(|kind| matcher.get_opposite_brace_token_type(kind))
    {
        let mut iterator = HighlighterIterator::new(text, size(offset - 1));
        l_brace_offset = find_paren(&mut iterator, opposite, text, false, true);
    }
    if !is_brace {
        return Ok(());
    }
    let marker = editor.create_range_marker(range(offset, offset + 1));
    match l_brace_offset {
        Some(l_brace_offset) => {
            reformat_editor(
                editor,
                Some(TextRange::new(l_brace_offset, size(offset))),
                &code_style_settings(),
            )
            .map_err(|error| failed(format!("cannot reformat: {error}")))?;
        }
        None => {
            adjust_line_indents_in_range(editor, range(offset, offset))?;
        }
    }
    let brace_offset = editor.marker_range(marker).map(|it| it.start());
    editor.dispose_range_marker(marker);
    if let Some(brace_offset) = brace_offset {
        editor.move_caret_to_offset(brace_offset + TextSize::new(1));
    }
    editor.remove_selection();
    commit(db, editor)
}

/// `TypedQuoteImpl.beforeQuoteTyped` with `RsQuoteHandler`: skips closing quotes and inserts
/// the closing quote of a new literal.
fn before_quote_typed(db: &RoverDb, editor: &mut Editor, quote: char) -> HookResult<bool> {
    if !matches!(quote, '"' | '\'' | '`') {
        return Ok(false);
    }
    let handler = RsQuoteHandler;
    let text = editor.text();
    let offset = editor.caret_offset();
    if is_typing_escape_quote(text, offset) {
        return Ok(false);
    }
    if usize::from(offset) < text.len() && char_at(text, usize::from(offset)) == Some(quote) {
        let iterator = HighlighterIterator::new(text, offset);
        if !iterator.at_end() && handler.is_closing_quote(&iterator, offset) {
            editor.move_caret_relatively(1);
            return Ok(true);
        }
    }
    insert_string_at_caret(editor, quote.encode_utf8(&mut [0; 4]))?;

    let text = editor.text();
    let offset = editor.caret_offset();
    let at_identifier = char_at(text, usize::from(offset)).is_some_and(is_identifier_part);
    let has_non_closed_literals = |editor: &Editor| {
        let offset = offset - TextSize::new(1);
        let mut iterator = HighlighterIterator::new(editor.text(), offset);
        !iterator.at_end() && handler.has_non_closed_literal(editor, &mut iterator, offset)
    };
    let iterator = HighlighterIterator::new(text, offset);
    let closing_quote = if iterator.at_end() {
        None
    } else {
        handler.get_closing_quote(&iterator, offset)
    };
    if let Some(closing_quote) = closing_quote
        && has_non_closed_literals(editor)
        && !at_identifier
    {
        handler
            .insert_closing_quote(editor, offset, &closing_quote)
            .map_err(edit_failed)?;
        if closing_quote.chars().count() == 1 {
            super::tab_out::register_empty_scope(db, editor, offset);
        }
        return Ok(true);
    }
    let iterator = HighlighterIterator::new(text, offset - TextSize::new(1));
    let is_opening_quote =
        !iterator.at_end() && handler.is_opening_quote(&iterator, offset - TextSize::new(1));
    if is_opening_quote && has_non_closed_literals(editor) && !at_identifier {
        editor
            .insert_string(offset, quote.encode_utf8(&mut [0; 4]))
            .map_err(edit_failed)?;
        super::tab_out::register_empty_scope(db, editor, offset);
    }
    Ok(true)
}

/// `TypedQuoteImpl.isTypingEscapeQuote`: the quote follows an odd number of backslashes inside a
/// literal.
fn is_typing_escape_quote(text: &str, offset: TextSize) -> bool {
    let offset = usize::from(offset);
    if offset == 0 {
        return false;
    }
    let slash_count = text.as_bytes()[..offset]
        .iter()
        .rev()
        .take_while(|&&b| b == b'\\')
        .count();
    if slash_count % 2 == 0 {
        return false;
    }
    let iterator = HighlighterIterator::new(text, size(offset - 1));
    !iterator.at_end() && RsQuoteHandler.is_inside_literal(&iterator)
}

/// `EnterAction.insertNewLineAtCaret`: inserts a line break keeping the indent of the nearest
/// non-empty line up to the caret column.
fn insert_new_line_at_caret(editor: &mut Editor) -> HookResult<()> {
    delete_selected_text(editor)?;
    let text = editor.text();
    let caret = usize::from(editor.caret_offset());
    let caret_line_start = line_start(text, caret);
    let column = text[caret_line_start..caret].chars().count();
    let mut indent_line_start = caret_line_start;
    while indent_line_start > 0
        && shift_forward_until(text, indent_line_start, b"\n") == indent_line_start
    {
        indent_line_start = line_start(text, indent_line_start - 1);
    }
    let indent: String = text[indent_line_start..]
        .chars()
        .take_while(|&c| c != '\n')
        .take(column)
        .take_while(|&c| c == ' ' || c == '\t')
        .collect();
    insert_string_at_caret(editor, &format!("\n{indent}"))?;
    editor.remove_selection();
    Ok(())
}

type EnterDelegate =
    fn(&RoverDb, &mut Editor, &mut TextSize, &mut TextSize) -> HookResult<EnterHandlerResult>;

/// `EnterHandler.executeWriteActionInner` with the Enter handler delegates of the platform and
/// of Rust in the order of their registration.
fn enter(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    delete_selected_text(editor)?;
    let caret = usize::from(editor.caret_offset());
    let text = editor.text();
    let bytes = text.as_bytes();
    if caret < text.len() && bytes[caret] != b'\n' {
        let offset1 = shift_backward(text, caret as isize, b" \t");
        if offset1 < 0 || bytes[offset1 as usize] == b'\n' {
            let offset2 = shift_forward(text, (offset1 + 1) as usize, b" \t");
            if offset2 < text.len() && bytes[offset2] != b'\n' {
                // In the leading spaces of a non-empty line.
                return insert_new_line_at_caret(editor);
            }
        }
    }

    let delegates: [EnterDelegate; 5] = [
        enter_after_unmatched_brace,
        enter_between_braces,
        |db, editor, caret_offset, caret_advance| {
            Ok(RsEnterInLineCommentHandler.preprocess_enter(
                db,
                editor,
                caret_offset,
                caret_advance,
            ))
        },
        |db, editor, caret_offset, caret_advance| {
            Ok(RsEnterInStringLiteralHandler.preprocess_enter(
                db,
                editor,
                caret_offset,
                caret_advance,
            ))
        },
        enter_in_block_comment,
    ];
    let mut caret_offset = size(caret);
    let mut caret_advance = TextSize::ZERO;
    let mut skip_indent = false;
    for delegate in delegates {
        commit(db, editor)?;
        match delegate(db, editor, &mut caret_offset, &mut caret_advance)? {
            EnterHandlerResult::Stop => return Ok(()),
            EnterHandlerResult::Continue => {}
            EnterHandlerResult::DefaultSkipIndent => {
                skip_indent = true;
                break;
            }
            EnterHandlerResult::Default | EnterHandlerResult::DefaultForceIndent => break,
        }
    }

    editor.move_caret_to_offset(caret_offset);
    insert_new_line_at_caret(editor)?;
    if skip_indent {
        return Ok(());
    }
    let text = editor.text();
    let mut offset = shift_forward(text, usize::from(caret_offset) + 1, b" \t");
    if is_at_line_end(text, offset) {
        offset = usize::from(editor.caret_offset());
    }
    let indent_adjusted = do_enter(editor, offset, caret_advance)?;
    if !indent_adjusted {
        // `CodeStyleManager.scheduleIndentAdjustment`
        let text = editor.text();
        let line_start = line_start(text, usize::from(editor.caret_offset()));
        if let Some(indent) = line_indent(editor, line_start) {
            replace_line_indent(editor, line_start, &indent)?;
        }
    }
    commit(db, editor)
}

/// `EnterHandler.DoEnterAction` without doc comments, which Rust leaves to its own handlers:
/// indents the new line and moves the caret. Returns whether the indent was adjusted.
fn do_enter(editor: &mut Editor, offset: usize, caret_advance: TextSize) -> HookResult<bool> {
    let mut offset = offset;
    let indent = line_indent(editor, offset);
    if let Some(indent) = &indent {
        offset = adjust_line_indent_no_commit(editor, offset, indent)?;
    }
    let text = editor.text();
    offset = offset.min(text.len());
    let mut caret = offset;
    if caret_advance != TextSize::ZERO {
        caret = (offset + usize::from(caret_advance)).min(shift_forward_until(text, offset, b"\n"));
    }
    editor.move_caret_to_offset(size(caret));
    editor.remove_selection();
    Ok(indent.is_some())
}

/// `EnterHandler.adjustLineIndentNoCommit`: replaces the indent of the line of `offset`,
/// returning where `offset` ends up.
fn adjust_line_indent_no_commit(
    editor: &mut Editor,
    offset: usize,
    indent: &str,
) -> HookResult<usize> {
    let text = editor.text();
    let indent_start = line_start(text, offset);
    let indent_end = shift_forward(text, indent_start, b" \t");
    editor
        .replace_string(range(indent_start, indent_end), indent)
        .map_err(edit_failed)?;
    Ok(if offset <= indent_end {
        indent_start + indent.len()
    } else {
        offset + indent.len() - (indent_end - indent_start)
    })
}

/// Replaces the indent of the line starting at `line_start` if it differs from `indent`.
/// Returns whether the text changed.
fn replace_line_indent(editor: &mut Editor, line_start: usize, indent: &str) -> HookResult<bool> {
    let indent_end = shift_forward(editor.text(), line_start, b" \t");
    if editor.text()[line_start..indent_end] == *indent {
        return Ok(false);
    }
    editor
        .replace_string(range(line_start, indent_end), indent)
        .map_err(edit_failed)?;
    Ok(true)
}

fn render_indent(indent: IndentData, options: &IndentOptions) -> String {
    if options.use_tab_character {
        let tab_size = options.tab_size.max(1) as i32;
        let tabs = (indent.indent_spaces / tab_size).max(0) as usize;
        let spaces = (indent.indent_spaces % tab_size + indent.spaces).max(0) as usize;
        format!("{}{}", "\t".repeat(tabs), " ".repeat(spaces))
    } else {
        " ".repeat(indent.total().max(0) as usize)
    }
}

/// The ranges of the leaf blocks of the formatting model, in document order.
fn leaf_block_ranges(block: &dyn Block, ranges: &mut Vec<TextRange>) {
    let children = if block.is_leaf() {
        Vec::new()
    } else {
        block.sub_blocks()
    };
    if children.is_empty() {
        let range = block.text_range();
        if !range.is_empty() {
            ranges.push(range);
        }
        return;
    }
    for child in &children {
        leaf_block_ranges(&**child, ranges);
    }
}

/// `CodeStyleManager.getLineIndent` in the `ADJUST_INDENT_ON_ENTER` mode: the indent the
/// formatter gives the line of `offset`, `None` inside a comment or a leaf block.
fn line_indent(editor: &Editor, offset: usize) -> Option<String> {
    let text = editor.text();
    if text.is_empty() {
        return None;
    }
    let root = parse_file(text, editor.file_id()).syntax_node();
    match find_element_at(&root, size(offset)) {
        None if offset != text.len() => return None,
        Some(token)
            if is_plain_comment(&token)
                && offset > 0
                && token.text_range().contains(size(offset - 1)) =>
        {
            return None;
        }
        _ => {}
    }
    let settings = code_style_settings();
    let block = RsFormattingModelBuilder.create_model(&root, &settings);
    let mut leaves = Vec::new();
    leaf_block_ranges(&*block, &mut leaves);
    let offset_size = size(offset);
    if leaves
        .iter()
        .any(|leaf| leaf.start() < offset_size && offset_size < leaf.end())
    {
        return None;
    }
    // The whitespace between the leaf blocks around `offset`.
    let ws_start = leaves
        .iter()
        .rev()
        .find(|leaf| leaf.end() <= offset_size)
        .map_or(0, |leaf| usize::from(leaf.end()));
    let ws_end = leaves
        .iter()
        .find(|leaf| leaf.start() >= offset_size)
        .map_or(text.len(), |leaf| usize::from(leaf.start()));
    if ws_end != text.len() && !text[offset..ws_end].contains('\n') {
        return Some(formatted_line_indent(
            &*block, text, offset, ws_start, ws_end, &settings,
        ));
    }
    let model = FormattingModel::new(&*block, text, settings.common_settings());
    let indent = model.indent_for_new_line_at(offset_size);
    Some(render_indent(
        indent,
        &settings.common_settings().indent_options,
    ))
}

fn is_plain_comment(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::BLOCK_COMMENT.raw() || token.kind() == SyntaxKind::EOL_COMMENT.raw()
}

/// The indent the formatter gives the leaf block following the whitespace `ws_start..ws_end`,
/// keeping the line breaks of the whitespace.
fn formatted_line_indent(
    block: &dyn Block,
    text: &str,
    offset: usize,
    ws_start: usize,
    ws_end: usize,
    settings: &CodeStyleSettings,
) -> String {
    let line_start = line_start(text, offset);
    let edit = format_ranges(
        block,
        text,
        &[range(ws_start, ws_end)],
        settings.common_settings(),
    );
    let mut whitespace = String::new();
    let mut position = ws_start;
    for indel in edit.iter() {
        let (start, end) = (
            usize::from(indel.delete.start()),
            usize::from(indel.delete.end()),
        );
        if start < position || end > ws_end {
            continue;
        }
        whitespace.push_str(&text[position..start]);
        whitespace.push_str(&indel.insert);
        position = end;
    }
    whitespace.push_str(&text[position..ws_end]);
    match whitespace.rfind('\n') {
        Some(line_break) => whitespace[line_break + 1..].to_owned(),
        None if ws_start >= line_start => whitespace,
        None => text[line_start..ws_end].to_owned(),
    }
}

/// `CodeStyleManager.adjustLineIndent(file, range)`: reindents the lines whose content starts
/// in `range`, keeping line breaks. Returns whether the text changed.
fn adjust_line_indents_in_range(editor: &mut Editor, range: TextRange) -> HookResult<bool> {
    let start = usize::from(range.start());
    let mut end = usize::from(range.end());
    let mut changed = false;
    let mut line = line_start(editor.text(), start);
    loop {
        let text = editor.text();
        let content = shift_forward(text, line, b" \t");
        if content > end {
            break;
        }
        if line > 0
            && content >= start
            && !is_at_line_end(text, content)
            && is_line_break_in_whitespace(editor, line - 1)
            && let Some(indent) = line_indent(editor, content)
        {
            let old_len = content - line;
            if replace_line_indent(editor, line, &indent)? {
                changed = true;
                end = end + indent.len() - old_len;
            }
        }
        match editor.text()[line..].find('\n') {
            Some(line_break) => line += line_break + 1,
            None => break,
        }
    }
    Ok(changed)
}

fn is_line_break_in_whitespace(editor: &Editor, offset: usize) -> bool {
    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    find_element_at(&root, size(offset))
        .is_some_and(|token| token.kind() == SyntaxKind::WHITE_SPACE.raw())
}

/// `EnterAfterUnmatchedBraceHandler`: Enter after an unmatched `{` inserts the closing braces.
fn enter_after_unmatched_brace(
    db: &RoverDb,
    editor: &mut Editor,
    caret_offset: &mut TextSize,
    _caret_advance: &mut TextSize,
) -> HookResult<EnterHandlerResult> {
    let caret = usize::from(*caret_offset);
    let max_r_brace_count = unmatched_l_braces_before(editor.text(), caret);
    if max_r_brace_count <= 0 {
        return Ok(EnterHandlerResult::Continue);
    }
    let r_brace_offset = r_brace_offset(db, editor, caret);
    let r_braces = r_braces_to_insert(editor.text(), caret, max_r_brace_count);

    editor
        .insert_string(size(r_brace_offset), &format!("\n{r_braces}"))
        .map_err(edit_failed)?;
    editor
        .insert_string(size(caret), "\n")
        .map_err(edit_failed)?;
    let indent_adjusted = adjust_line_indents_in_range(editor, range(caret, r_brace_offset + 2))?;
    editor
        .delete_string(range(caret, caret + 1))
        .map_err(edit_failed)?;
    if !indent_adjusted {
        let text = editor.text();
        let start = line_start(text, r_brace_offset);
        let indent_end = shift_forward(text, start, b" \t").min(r_brace_offset);
        let indent = text[start..indent_end].to_owned();
        if !indent.is_empty() {
            editor
                .insert_string(size(r_brace_offset + 1), &indent)
                .map_err(edit_failed)?;
        }
    }
    commit(db, editor)?;
    Ok(EnterHandlerResult::DefaultForceIndent)
}

/// `EnterAfterUnmatchedBraceHandler.getUnmatchedLBracesNumberBefore`.
fn unmatched_l_braces_before(text: &str, offset: usize) -> i32 {
    if offset == 0 || text.as_bytes()[offset - 1] != b'{' {
        return -1;
    }
    let matcher = RsBraceMatcher::new();
    let mut iterator = HighlighterIterator::new(text, size(offset - 1));
    if !matcher.is_l_brace_token(&mut iterator, text)
        || !matcher.is_structural_brace(&iterator, text)
    {
        return -1;
    }
    let mut iterator = HighlighterIterator::new(text, TextSize::ZERO);
    let mut l_braces_before_offset = 0;
    let mut r_braces_after_offset = 0;
    while !iterator.at_end() {
        if iterator.syntax_kind().is_some() && matcher.is_structural_brace(&iterator, text) {
            let before_offset = usize::from(iterator.start()) < offset;
            if matcher.is_l_brace_token(&mut iterator, text) {
                if before_offset {
                    l_braces_before_offset += 1;
                } else {
                    r_braces_after_offset -= 1;
                }
            } else if matcher.is_r_brace_token(&mut iterator, text) {
                if before_offset {
                    if l_braces_before_offset > 0 {
                        l_braces_before_offset -= 1;
                    }
                } else {
                    r_braces_after_offset += 1;
                    if r_braces_after_offset == l_braces_before_offset {
                        return 0;
                    }
                }
            }
        }
        iterator.advance();
    }
    l_braces_before_offset - r_braces_after_offset
}

/// `EnterAfterUnmatchedBraceHandler.generateStringToInsert`.
fn r_braces_to_insert(text: &str, caret: usize, max_r_brace_count: i32) -> String {
    let mut braces = 0;
    for &b in text.as_bytes()[..caret].iter().rev() {
        if braces >= max_r_brace_count {
            break;
        }
        if b == b'{' {
            braces += 1;
        } else if !matches!(b, b' ' | b'\n' | b'\t') {
            break;
        }
    }
    "}".repeat(braces.max(1) as usize)
}

/// `EnterAfterUnmatchedBraceHandler.getRBraceOffset`.
fn r_brace_offset(db: &RoverDb, editor: &Editor, caret: usize) -> usize {
    let text = editor.text();
    let mut offset = shift_forward(text, caret, b" \t");
    if offset < text.len() && !b")];,%<?".contains(&text.as_bytes()[offset]) {
        offset = db.rust_syntax(editor.file_id()).map_or(offset, |root| {
            offset_to_insert_closing_brace(&root, text, offset)
        });
    }
    offset.min(text.len())
}

/// `EnterAfterUnmatchedBraceHandler.calculateOffsetToInsertClosingBrace`: the end of the
/// largest element starting at `offset`, or the end of the line.
fn offset_to_insert_closing_brace(root: &SyntaxNode, text: &str, offset: usize) -> usize {
    let line_end = || shift_forward_until(text, offset, b"\n");
    let Some(token) = find_element_at(root, size(offset)) else {
        return line_end();
    };
    if token.kind() == SyntaxKind::WHITE_SPACE.raw() {
        return line_end();
    }
    let mut element = SyntaxElement::Token(token.clone());
    let mut parent = token.parent();
    while let Some(node) = parent {
        if usize::from(node.text_range().start()) != offset {
            break;
        }
        parent = node.parent();
        element = SyntaxElement::Node(node);
    }
    if usize::from(text_offset(&element)) != offset {
        return line_end();
    }
    usize::from(element.text_range().end())
}

/// `PsiElement.getTextOffset`: the name identifier of named elements, the start otherwise.
fn text_offset(element: &SyntaxElement) -> TextSize {
    let start = element.text_range().start();
    let SyntaxElement::Node(node) = element else {
        return start;
    };
    let Some(kind) = SyntaxKind::from_raw(node.kind()) else {
        return start;
    };
    let name_identifier = match kind {
        SyntaxKind::FUNCTION
        | SyntaxKind::CONSTANT
        | SyntaxKind::TYPE_ALIAS
        | SyntaxKind::STRUCT_ITEM
        | SyntaxKind::ENUM_ITEM
        | SyntaxKind::ENUM_VARIANT
        | SyntaxKind::TRAIT_ITEM
        | SyntaxKind::TRAIT_ALIAS
        | SyntaxKind::MOD_ITEM
        | SyntaxKind::MOD_DECL_ITEM
        | SyntaxKind::EXTERN_CRATE_ITEM
        | SyntaxKind::NAMED_FIELD_DECL
        | SyntaxKind::TYPE_PARAMETER
        | SyntaxKind::CONST_PARAMETER
        | SyntaxKind::MACRO_2
        | SyntaxKind::PAT_BINDING => support::token(node, SyntaxKind::IDENTIFIER.raw()),
        SyntaxKind::MACRO => node
            .children_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .filter(|token| token.kind() == SyntaxKind::IDENTIFIER.raw())
            .nth(1),
        SyntaxKind::IMPL_ITEM => {
            let item = RsImplItem::cast(node.clone());
            return item
                .as_ref()
                .and_then(|item| item.type_reference())
                .map(|type_reference| type_reference.syntax().text_range().start())
                .or_else(|| {
                    item.and_then(|item| item.impl_())
                        .map(|impl_| impl_.text_range().start())
                })
                .unwrap_or(start);
        }
        _ => None,
    };
    name_identifier.map_or(start, |it| it.text_range().start())
}

/// `EnterBetweenBracesFinalHandler` with `EnterBetweenBracesAndBracketsDelegate`: Enter between
/// a pair of braces moves the closing brace to its own line.
fn enter_between_braces(
    db: &RoverDb,
    editor: &mut Editor,
    caret_offset: &mut TextSize,
    _caret_advance: &mut TextSize,
) -> HookResult<EnterHandlerResult> {
    let text = editor.text();
    let caret = usize::from(*caret_offset);
    let prev = shift_backward(text, caret as isize - 1, b" \t");
    let next = shift_forward(text, caret, b" \t");
    if prev < 0 || prev as usize >= text.len() || next >= text.len() {
        return Ok(EnterHandlerResult::Continue);
    }
    let prev = prev as usize;
    let is_brace_pair = matches!(
        (text.as_bytes()[prev], text.as_bytes()[next]),
        (b'(', b')') | (b'{', b'}') | (b'[', b']')
    );
    if !is_brace_pair {
        return Ok(EnterHandlerResult::Continue);
    }
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return Ok(EnterHandlerResult::Continue);
    };
    if find_element_at(&root, size(prev)) == find_element_at(&root, size(next)) {
        return Ok(EnterHandlerResult::Continue);
    }
    insert_new_line_at_caret(editor)?;
    let offset = usize::from(editor.caret_offset());
    if let Some(indent) = line_indent(editor, offset) {
        adjust_line_indent_no_commit(editor, offset, &indent)?;
    }
    commit(db, editor)?;
    Ok(EnterHandlerResult::Continue)
}

/// `EnterInBlockCommentHandler` with the Rust commenter, which has no documentation comment
/// prefixes: closes an unclosed block comment and keeps the text after a TODO aligned.
fn enter_in_block_comment(
    db: &RoverDb,
    editor: &mut Editor,
    caret_offset: &mut TextSize,
    _caret_advance: &mut TextSize,
) -> HookResult<EnterHandlerResult> {
    let caret = usize::from(*caret_offset);
    let text = editor.text();
    let Some(comment_start) = block_comment_start(text, caret) else {
        return Ok(EnterHandlerResult::Continue);
    };
    let before_whitespace = shift_backward(text, comment_start as isize - 1, b" \t");
    if before_whitespace > 0 && text.as_bytes()[before_whitespace as usize] != b'\n' {
        return Ok(EnterHandlerResult::Continue);
    }
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return Ok(EnterHandlerResult::Continue);
    };
    let Some(comment) = find_element_at(&root, size(comment_start))
        .filter(|token| token.kind() == SyntaxKind::BLOCK_COMMENT.raw())
    else {
        return Ok(EnterHandlerResult::Continue);
    };
    if !is_comment_complete(&comment) {
        let line_end = shift_forward_until(text, caret, b"\n");
        let prefix = &text[(before_whitespace + 1) as usize..comment_start];
        let closing = format!("\n{prefix} */");
        editor
            .insert_string(size(line_end), &closing)
            .map_err(edit_failed)?;
        return Ok(EnterHandlerResult::Default);
    }
    let line_start = line_start(text, caret);
    let line_end = shift_forward_until(text, caret, b"\n");
    if let Some(todo_offset) = todo_text_offset(text, line_start, caret)
        && todo_text_offset(text, line_start, line_end) == Some(todo_offset)
    {
        let non_ws_line_start = shift_forward(text, line_start, b" \t");
        if todo_offset >= non_ws_line_start {
            let additional_indent = todo_offset - non_ws_line_start + 1;
            editor
                .insert_string(size(caret), &" ".repeat(additional_indent))
                .map_err(edit_failed)?;
        }
    }
    Ok(EnterHandlerResult::Continue)
}

/// `EnterInBlockCommentHandler.getBlockCommentStartOffset`.
fn block_comment_start(text: &str, offset: usize) -> Option<usize> {
    let iterator = HighlighterIterator::new(text, size(offset));
    if iterator.at_end() || iterator.syntax_kind() != Some(SyntaxKind::BLOCK_COMMENT) {
        return None;
    }
    let token_start = usize::from(iterator.start());
    let token_end = usize::from(iterator.end());
    let prefix_end = token_start + "/*".len();
    if prefix_end > token_end || prefix_end > offset {
        return None;
    }
    if text[prefix_end..token_end].ends_with("*/") && offset > token_end - "*/".len() {
        return None;
    }
    Some(token_start)
}

/// `EnterHandler.isCommentComplete` for a Rust block comment.
fn is_comment_complete(comment: &SyntaxToken) -> bool {
    let comment_text = comment.text();
    if !comment_text.ends_with("*/") {
        return false;
    }
    let body = &comment_text["/*".len()..];
    let mut iterator = HighlighterIterator::new(body, TextSize::ZERO);
    loop {
        if iterator.at_end() {
            return false;
        }
        if iterator.syntax_kind() == Some(SyntaxKind::BLOCK_COMMENT) {
            return false;
        }
        if usize::from(iterator.end()) == body.len() {
            return !is_invalid_psi(comment);
        }
        iterator.advance();
    }
}

/// `EnterHandler.isInvalidPsi`: an error element follows the comment or directly precedes it.
fn is_invalid_psi(comment: &SyntaxToken) -> bool {
    let is_error = |element: &SyntaxElement| element.kind() == SyntaxKind::ERROR.raw();
    let mut next = comment.next_sibling_or_token();
    while let Some(element) = next {
        if is_error(&element) {
            return true;
        }
        next = match &element {
            SyntaxElement::Node(node) => node.next_sibling_or_token(),
            SyntaxElement::Token(token) => token.next_sibling_or_token(),
        };
    }
    comment
        .prev_sibling_or_token()
        .is_some_and(|element| is_error(&element))
}

/// The offset of the first match of the default TODO patterns (`\btodo\b.*`, `\bfixme\b.*`,
/// case-insensitive) in `text[start..end]`, `EnterInCommentUtil.getTodoTextOffset`.
fn todo_text_offset(text: &str, start: usize, end: usize) -> Option<usize> {
    let input = &text[start..end];
    ["todo", "fixme"]
        .iter()
        .find_map(|word| find_word(input, word))
        .map(|offset| start + offset)
}

fn find_word(input: &str, word: &str) -> Option<usize> {
    let is_word_char = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    input.char_indices().map(|(index, _)| index).find(|&index| {
        let end = index + word.len();
        input
            .get(index..end)
            .is_some_and(|candidate| candidate.eq_ignore_ascii_case(word))
            && !is_word_char(input[..index].chars().next_back())
            && !is_word_char(input[end..].chars().next())
    })
}

/// `BackspaceHandler.handleBackspace` with the backspace handler delegates of the platform and
/// of Rust (`RsRawLiteralHashesDeleter`, `RsAngleBraceBackspaceHandler`): deletes the char
/// before the caret together with the closing brace or quote paired with it.
fn backspace(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    if editor.has_selection() {
        return delete_selected_text(editor);
    }
    let caret = usize::from(editor.caret_offset());
    let Some(c) = editor.text()[..caret].chars().next_back() else {
        return Ok(());
    };
    let offset = caret - c.len_utf8();

    let mut smart_indenting = SmartIndentingBackspace::default();
    let mut raw_literal_hashes = RsRawLiteralHashesDeleter::new();
    let mut angle_brace = RsAngleBraceBackspaceHandler::default();
    let is_bmp = u32::from(c) <= 0xFFFF;
    if is_bmp {
        smart_indenting.before_char_deleted(c, editor)?;
        raw_literal_hashes.before_char_deleted(db, c, editor);
        angle_brace.before_char_deleted(db, c, editor);
    }
    let iterator = HighlighterIterator::new(editor.text(), size(offset));
    let was_closing_quote = RsQuoteHandler.is_closing_quote(&iterator, size(offset));

    editor
        .delete_string(range(offset, caret))
        .map_err(edit_failed)?;
    editor.move_caret_to_offset(size(offset));

    if is_bmp
        && (smart_indenting.char_deleted(editor)?
            || raw_literal_hashes.char_deleted(db, c, editor)
            || angle_brace.char_deleted(db, c, editor))
    {
        return commit(db, editor);
    }

    let text = editor.text();
    let Some(next) = char_at(text, offset) else {
        return commit(db, editor);
    };
    match c {
        '(' | '[' | '{' => {
            let closing = match c {
                '(' => ')',
                '[' => ']',
                _ => '}',
            };
            if next != closing {
                return commit(db, editor);
            }
            let matcher = RsBraceMatcher::new();
            let mut iterator = HighlighterIterator::new(text, size(offset));
            if !matcher.is_l_brace_token(&mut iterator, text)
                && !matcher.is_r_brace_token(&mut iterator, text)
            {
                return commit(db, editor);
            }
            if let Some(kind) = iterator.syntax_kind()
                && let Some(r_paren_offset) = find_paren(&mut iterator, kind, text, true, false)
            {
                let mut iterator = HighlighterIterator::new(text, r_paren_offset);
                if match_brace(&mut iterator, text, false) {
                    return commit(db, editor);
                }
            }
            editor
                .delete_string(range(offset, offset + 1))
                .map_err(edit_failed)?;
        }
        '"' | '\'' | '`' => {
            if next != c || was_closing_quote {
                return commit(db, editor);
            }
            let iterator = HighlighterIterator::new(text, size(offset));
            if !RsQuoteHandler.is_opening_quote(&iterator, size(offset)) {
                return commit(db, editor);
            }
            editor
                .delete_string(range(offset, offset + 1))
                .map_err(edit_failed)?;
        }
        _ => {}
    }
    commit(db, editor)
}

/// `SmartIndentingBackspaceHandler`, active in the default `AUTOINDENT` backspace mode:
/// Backspace in the indent of a line moves the line to its formatter indent, or joins it with
/// the previous blank line.
#[derive(Debug, Default)]
struct SmartIndentingBackspace {
    enabled: bool,
    replacement: Option<String>,
    start_offset: usize,
}

impl SmartIndentingBackspace {
    fn before_char_deleted(&mut self, c: char, editor: &Editor) -> HookResult<()> {
        self.enabled = false;
        if !matches!(c, ' ' | '\t' | '\n' | '\r') {
            return Ok(());
        }
        self.enabled = true;
        let text = editor.text();
        let caret = usize::from(editor.caret_offset());
        let caret_line_start = line_start(text, caret);
        let before_whitespace = (shift_backward(text, caret as isize - 1, b" \t") + 1) as usize;
        if before_whitespace != caret_line_start {
            self.replacement = None;
            return Ok(());
        }
        self.replacement = line_indent(editor, caret_line_start);
        let Some(replacement) = &self.replacement else {
            return Ok(());
        };
        let tab_size = code_style_settings()
            .common_settings()
            .indent_options
            .tab_size
            .max(1) as usize;
        let target_column = indent_width(replacement, tab_size);
        let end_offset = shift_forward(text, caret, b" \t");
        let current_column = indent_width(&text[caret_line_start..caret.max(end_offset)], tab_size);
        if current_column > target_column {
            self.start_offset = caret_line_start;
        } else if caret_line_start == 0 {
            self.start_offset = 0;
            self.replacement = Some(String::new());
        } else {
            let prev_line_end = caret_line_start - 1;
            self.start_offset =
                (shift_backward(text, prev_line_end as isize - 1, b" \t") + 1) as usize;
            if self.start_offset != line_start(text, prev_line_end) || self.start_offset == 0 {
                self.replacement = Some(" ".repeat(joined_lines_spacing(editor, end_offset)));
            }
        }
        Ok(())
    }

    fn char_deleted(&mut self, editor: &mut Editor) -> HookResult<bool> {
        if !self.enabled {
            return Ok(false);
        }
        let Some(replacement) = &self.replacement else {
            return Ok(false);
        };
        let end_offset = shift_forward(editor.text(), usize::from(editor.caret_offset()), b" \t");
        editor
            .replace_string(range(self.start_offset, end_offset), replacement)
            .map_err(edit_failed)?;
        editor.move_caret_to_offset(size(self.start_offset + replacement.len()));
        Ok(true)
    }
}

/// `CodeStyle.getJoinedLinesSpacing`: the spaces the formatter puts between the block starting
/// at `offset` and its previous sibling, `FormatterImpl.getSpacingForBlockAtOffset`.
fn joined_lines_spacing(editor: &Editor, offset: usize) -> usize {
    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    let block = RsFormattingModelBuilder.create_model(&root, &code_style_settings());
    if block.text_range().start() == size(offset) {
        return 0;
    }
    spacing_for_sub_block_at_offset(&*block, size(offset)).unwrap_or(0)
}

/// The spacing before the first sub-block of `block` (in depth-first order) starting at
/// `offset`, `None` if there is no such block.
fn spacing_for_sub_block_at_offset(block: &dyn Block, offset: TextSize) -> Option<usize> {
    let range = block.text_range();
    if range.start() > offset || range.end() < offset || block.is_leaf() {
        return None;
    }
    let children = block.sub_blocks();
    for (index, child) in children.iter().enumerate() {
        if child.text_range().start() == offset {
            let Some(previous) = index.checked_sub(1).map(|it| &children[it]) else {
                return Some(0);
            };
            let spaces = block
                .spacing(Some(&**previous), &**child)
                .map_or(0, |it| it.min_spaces().max(0));
            return Some(spaces as usize);
        }
        if let Some(spaces) = spacing_for_sub_block_at_offset(&**child, offset) {
            return Some(spaces);
        }
    }
    None
}

/// The width of whitespace in columns, tabs going to the next tab stop.
fn indent_width(indent: &str, tab_size: usize) -> usize {
    indent.chars().fold(0, |width, c| match c {
        '\t' => tab_size * (width / tab_size + 1),
        _ => width + 1,
    })
}
