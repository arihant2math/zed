//! The `CommentByLineComment` and `CommentByBlockComment` actions, IntelliJ's
//! `CommentByLineCommentHandler` and `CommentByBlockCommentHandler` for one caret, driving the
//! self-managing Rust commenter.

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_ide::commenter::{CommentHolder, RsCommenter};
use rover_ide::formatter::CodeStyleSettings;
use rover_ide::framework::{Editor, IndentOptions};
use rover_syntax::lexer::rs_lexer::RsLexer;
use rover_syntax::red::{SyntaxNode, SyntaxToken, TokenAtOffset};
use rover_syntax::token_type::RS_COMMENTS;
use rover_test_harness::hooks::{HookError, HookResult};

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

fn size(offset: usize) -> TextSize {
    TextSize::new(offset as u32)
}

fn line_count(text: &str) -> usize {
    text.matches('\n').count() + 1
}

fn line_number(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count()
}

fn line_start(text: &str, line: usize) -> usize {
    if line == 0 {
        return 0;
    }
    text.match_indices('\n')
        .nth(line - 1)
        .map_or(text.len(), |(index, _)| index + 1)
}

fn line_end(text: &str, line: usize) -> usize {
    let start = line_start(text, line);
    text[start..].find('\n').map_or(text.len(), |it| start + it)
}

/// `CharArrayUtil.shiftForward(text, offset, " \t")`.
fn shift_forward(text: &str, mut offset: usize) -> usize {
    let bytes = text.as_bytes();
    while offset < bytes.len() && matches!(bytes[offset], b' ' | b'\t') {
        offset += 1;
    }
    offset
}

/// `DocumentUtil.isLineEmpty`: whether the line, including its line break, is whitespace.
fn is_line_empty(text: &str, line: usize) -> bool {
    let start = line_start(text, line);
    let end = line_end(text, line).min(text.len().saturating_sub(1));
    text.as_bytes()
        .get(start..=end)
        .is_none_or(|bytes| bytes.iter().all(u8::is_ascii_whitespace))
}

/// The logical column at the end of `prefix`, a prefix of a line.
fn column(prefix: &str, tab_size: usize) -> usize {
    prefix.chars().fold(0, |column, c| match c {
        '\t' => (column / tab_size + 1) * tab_size,
        _ => column + 1,
    })
}

/// The offset in `line` of the logical column `target`, the end of the line if it is shorter.
fn offset_at_column(line: &str, target: usize, tab_size: usize) -> usize {
    let mut column = 0;
    for (index, c) in line.char_indices() {
        if column >= target {
            return index;
        }
        column = match c {
            '\t' => (column / tab_size + 1) * tab_size,
            _ => column + 1,
        };
    }
    line.len()
}

/// IntelliJ's `IndentData`: an indent of tab-width units followed by alignment spaces.
#[derive(Debug, Clone, Copy, Default)]
struct IndentData {
    indent_spaces: usize,
    spaces: usize,
}

impl IndentData {
    /// `IndentData.createFrom` of a whitespace text.
    fn from_whitespace(text: &str, tab_size: usize) -> IndentData {
        let mut indent = 0;
        let mut alignment = 0;
        let mut has_tabs = false;
        let mut in_alignment_area = false;
        for c in text.bytes() {
            match c {
                b'\t' if in_alignment_area => alignment = (alignment / tab_size + 1) * tab_size,
                b'\t' => {
                    has_tabs = true;
                    indent += tab_size;
                }
                _ if has_tabs => {
                    in_alignment_area = true;
                    alignment += 1;
                }
                _ => indent += 1,
            }
        }
        IndentData {
            indent_spaces: indent,
            spaces: alignment,
        }
    }

    fn total_spaces(self) -> usize {
        self.indent_spaces + self.spaces
    }

    fn min(first: Option<IndentData>, second: Option<IndentData>) -> Option<IndentData> {
        match (first, second) {
            (Some(first), Some(second)) if first.total_spaces() >= second.total_spaces() => {
                Some(second)
            }
            (Some(first), _) => Some(first),
            (None, second) => second,
        }
    }

    /// `IndentInfo.generateNewWhiteSpace` of this indent on the same line.
    fn whitespace(self, options: &IndentOptions) -> String {
        let size = self.total_spaces();
        if options.use_tab_character {
            let tab_size = options.tab_size as usize;
            let mut whitespace = "\t".repeat(size / tab_size);
            whitespace.push_str(&" ".repeat(size % tab_size));
            whitespace
        } else {
            " ".repeat(size)
        }
    }
}

/// `CommentUtil.getMinLineIndent`: the least indent of the non-empty lines, of the next line
/// if the only line is empty.
fn min_line_indent(text: &str, line1: usize, line2: usize, tab_size: usize) -> Option<IndentData> {
    let mut min_indent = None;
    for line in line1..=line2 {
        let start = line_start(text, line);
        let text_start = shift_forward(text, start);
        if matches!(text.as_bytes().get(text_start), Some(b'\n' | b'\r')) {
            continue;
        }
        let indent = IndentData::from_whitespace(&text[start..text_start], tab_size);
        min_indent = IndentData::min(min_indent, Some(indent));
    }
    if min_indent.is_none() && line1 == line2 && line1 + 1 < line_count(text) {
        return min_line_indent(text, line1 + 1, line1 + 1, tab_size);
    }
    min_indent
}

/// `CommentByLineCommentHandler.computeMinIndent`: the least indent of the lines and of a
/// line comment just above them.
fn compute_min_indent(text: &str, line1: usize, line2: usize, tab_size: usize) -> IndentData {
    let mut min_indent = min_line_indent(text, line1, line2, tab_size);
    if line1 > 0 {
        let start = line_start(text, line1 - 1);
        let comment_start = shift_forward(text, start);
        if text[comment_start..].starts_with(RsCommenter.line_comment_prefix()) {
            let indent = IndentData::from_whitespace(&text[start..comment_start], tab_size);
            min_indent = IndentData::min(min_indent, Some(indent));
        }
    }
    min_indent.unwrap_or_default()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CaretUpdate {
    PutAtCommentStart,
    ShiftDown,
    RestoreSelection,
}

fn indent_options(db: &RoverDb) -> IndentOptions {
    db.try_service::<CodeStyleSettings>()
        .map(|settings| settings.common_settings().indent_options.clone())
        .unwrap_or_default()
}

/// Runs an edit of the commenter on the document of `editor`.
fn edit_document<T>(editor: &mut Editor, edit: impl FnOnce(&mut Document) -> T) -> HookResult<T> {
    let mut document = Document::new(editor.file_id(), editor.text());
    let result = edit(&mut document);
    editor
        .apply_edit(document.pending_edit())
        .map_err(|error| failed(format!("cannot edit the document: {error:?}")))?;
    Ok(result)
}

/// A run of lines commented or uncommented together, `CommentByLineCommentHandler.Block`.
struct Block<'a> {
    db: &'a RoverDb,
    state: CommentHolder,
    start_line: usize,
    end_line: usize,
    /// The offsets of the comments of the commented lines.
    comment_starts: Vec<Option<usize>>,
}

impl Block<'_> {
    fn uncomment(&self, editor: &mut Editor) -> HookResult<()> {
        for line in (self.start_line..=self.end_line).rev() {
            let Some(offset) = self.comment_starts[line - self.start_line] else {
                continue;
            };
            edit_document(editor, |document| {
                RsCommenter.uncomment_line(
                    self.db,
                    line as u32,
                    size(offset),
                    document,
                    &self.state,
                )
            })?;
        }
        Ok(())
    }

    /// `doIndentCommenting`: comments the lines at their least indent, the
    /// `LINE_COMMENT_AT_FIRST_COLUMN` option being off for Rust.
    fn comment_with_indent(&self, editor: &mut Editor) -> HookResult<()> {
        let options = indent_options(self.db);
        let tab_size = options.tab_size.max(1) as usize;
        let min_indent =
            compute_min_indent(editor.text(), self.start_line, self.end_line, tab_size);
        let new_space = min_indent.whitespace(&options);
        for line in (self.start_line..=self.end_line).rev() {
            let text = editor.text();
            let start = line_start(text, line);
            let mut offset = start;
            let mut reindent = false;
            while IndentData::from_whitespace(&text[start..offset], tab_size).total_spaces()
                < min_indent.total_spaces()
            {
                if !matches!(text.as_bytes().get(offset), Some(b' ' | b'\t')) {
                    reindent = true;
                    break;
                }
                offset += 1;
            }
            if reindent {
                editor
                    .replace_string(TextRange::new(size(start), size(offset)), &new_space)
                    .map_err(|error| failed(format!("cannot edit the document: {error}")))?;
                offset = start + new_space.len();
            }
            edit_document(editor, |document| {
                RsCommenter.comment_line(self.db, line as u32, size(offset), document, &self.state)
            })?;
        }
        Ok(())
    }
}

/// `CommentByLineComment`: comments the lines of the selection or the caret, or uncomments them
/// if all of them are commented, then moves the caret to the next line.
pub fn comment_by_line_comment(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    let file =
        RsFileBase::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))?;
    let text = editor.text();
    if text.is_empty() {
        return Ok(());
    }
    let selection = editor.selection_range();
    let (start, end) = match selection {
        Some(range) => (usize::from(range.start()), usize::from(range.end())),
        None => {
            let caret = usize::from(editor.caret_offset());
            (caret, caret)
        }
    };
    let has_selection = selection.is_some();
    let start_line = line_number(text, start);
    let mut end_line = line_number(text, end);
    if end_line > start_line && line_start(text, end_line) == end {
        end_line -= 1;
    }
    let whole_lines_selected = !has_selection
        || start == line_start(text, start_line)
            && end == line_end(text, line_number(text, end - 1)) + 1;
    let caret_update = if !has_selection && is_line_empty(text, start_line) {
        Some(CaretUpdate::PutAtCommentStart)
    } else if !has_selection {
        Some(CaretUpdate::ShiftDown)
    } else if whole_lines_selected {
        Some(CaretUpdate::RestoreSelection)
    } else {
        None
    };

    let state = RsCommenter.create_line_commenting_state(
        start_line as u32,
        end_line as u32,
        editor.document(),
        &file,
    );
    let single_line = start_line == end_line;
    let mut comment_starts = vec![None; end_line - start_line + 1];
    let mut all_lines_commented = true;
    let mut has_commented_non_empty_line = false;
    for line in start_line..=end_line {
        let comment_start = shift_forward(text, line_start(text, line));
        let commented = RsCommenter.is_line_commented(
            line as u32,
            size(comment_start),
            editor.document(),
            &state,
        );
        let empty = is_line_empty(text, line);
        if commented {
            comment_starts[line - start_line] = Some(comment_start);
            has_commented_non_empty_line |= !empty;
        } else if single_line || !empty {
            all_lines_commented = false;
        }
    }
    if all_lines_commented && !single_line && !has_commented_non_empty_line {
        all_lines_commented = false;
    }

    let block = Block {
        db,
        state,
        start_line,
        end_line,
        comment_starts,
    };
    if all_lines_commented {
        block.uncomment(editor)?;
    } else {
        block.comment_with_indent(editor)?;
    }

    let text = editor.text();
    match caret_update {
        Some(CaretUpdate::PutAtCommentStart) => {
            let prefix =
                RsCommenter.comment_prefix(start_line as u32, editor.document(), &block.state);
            let offset = shift_forward(text, line_start(text, start_line)) + prefix.len();
            let offset = shift_forward(text, offset).min(text.len());
            editor.move_caret_to_offset(size(offset));
        }
        Some(CaretUpdate::ShiftDown) => {
            let caret = usize::from(editor.caret_offset());
            let line = line_number(text, caret);
            if line + 1 < line_count(text) {
                let tab_size = indent_options(db).tab_size.max(1) as usize;
                let target = column(&text[line_start(text, line)..caret], tab_size);
                let next_start = line_start(text, line + 1);
                let next_line = &text[next_start..line_end(text, line + 1)];
                let offset = next_start + offset_at_column(next_line, target, tab_size);
                editor.move_caret_to_offset(size(offset));
            }
        }
        Some(CaretUpdate::RestoreSelection) => {
            let range = editor
                .selection_range()
                .unwrap_or_else(|| TextRange::empty(editor.caret_offset()));
            let start = line_start(text, line_number(text, usize::from(range.start())));
            editor.set_selection(size(start), range.end());
        }
        None => {}
    }
    commit(db, editor)
}

/// `CommonCodeStyleSettings.LINE_COMMENT_ADD_SPACE` of Rust, which is on by default and which the
/// engine's `CommentHolder::use_space_after_line_comment` cannot turn off.
pub fn set_line_comment_add_space(_db: &RoverDb, enabled: bool) -> HookResult<()> {
    if enabled {
        Ok(())
    } else {
        Err(failed(
            "the engine has no `LINE_COMMENT_ADD_SPACE` code style option: \
             `CommentHolder::use_space_after_line_comment` is always true",
        ))
    }
}

/// `CommonCodeStyleSettings.BLOCK_COMMENT_ADD_SPACE` of Rust, which is off.
const BLOCK_COMMENT_ADD_SPACE: bool = false;

fn commit(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map(drop)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))
}

/// The logical line and column of `offset`.
fn logical_position(text: &str, offset: usize, tab_size: usize) -> (usize, usize) {
    let line = line_number(text, offset);
    (
        line,
        column(&text[line_start(text, line)..offset], tab_size),
    )
}

/// The offset of a logical position, the end of its line if the column is past it and the end
/// of the text if the line is.
fn logical_position_to_offset(text: &str, line: usize, column: usize, tab_size: usize) -> usize {
    if line >= line_count(text) {
        return text.len();
    }
    let start = line_start(text, line);
    start + offset_at_column(&text[start..line_end(text, line)], column, tab_size)
}

/// The comment containing the leaf at `offset`, `getCommentAtOffset`.
fn comment_at_offset(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    let token = match root.token_at_offset(offset) {
        TokenAtOffset::None => None,
        TokenAtOffset::Single(token) => token.text_range().contains(offset).then_some(token),
        TokenAtOffset::Between(_, right) => Some(right),
    }?;
    RS_COMMENTS.contains(token.kind()).then_some(token)
}

/// `breaksExistingComment`: whether `offset` is inside a block comment, the only comment token
/// type the Rust commenter declares.
fn breaks_existing_comment(text: &str, offset: usize) -> bool {
    if offset == 0 {
        return false;
    }
    let offset = size(offset);
    RsLexer::new(text)
        .find(|token| token.range.end() >= offset)
        .is_some_and(|token| {
            token.kind == RsCommenter.block_comment_token_type() && token.range.end() > offset
        })
}

struct BlockCommenting<'a> {
    db: &'a RoverDb,
    state: CommentHolder,
    prefix: &'static str,
    suffix: &'static str,
}

impl BlockCommenting<'_> {
    /// `findCommentAtCaret`: the comment at the caret, inside the selection if there is one.
    fn comment_at_caret(&self, editor: &Editor) -> Option<TextRange> {
        let caret = i64::from(u32::from(editor.caret_offset()));
        let range = editor
            .selection_range()
            .unwrap_or_else(|| TextRange::empty(editor.caret_offset()));
        let mut offset = caret;
        if offset == i64::from(u32::from(range.end())) {
            offset -= 1;
        }
        if offset <= i64::from(u32::from(range.start())) {
            offset += 1;
        }
        let root = self.state.file.syntax(self.db);
        let comment = comment_at_offset(&root, TextSize::new(u32::try_from(offset).ok()?))?;
        let comment_range = comment.text_range();
        if editor.has_selection() && !range.contains_range(comment_range) {
            return None;
        }
        Some(comment_range)
    }

    /// `findCommentedRange`.
    fn commented_range(
        &self,
        editor: &Editor,
        start: TextSize,
        end: TextSize,
    ) -> Option<TextRange> {
        RsCommenter
            .block_comment_range(start, end, editor.document(), &self.state)
            .or_else(|| {
                let range = self.comment_at_caret(editor)?;
                let text = &editor.text()[range];
                (text.starts_with(self.prefix) && text.ends_with(self.suffix)).then_some(range)
            })
    }

    /// `commentRange`: wraps the range in a block comment and selects it, unless the range
    /// starts or ends inside a block comment.
    fn comment_range(&self, editor: &mut Editor, start: usize, end: usize) -> HookResult<()> {
        let text = editor.text();
        if breaks_existing_comment(text, start) || breaks_existing_comment(text, end) {
            return Ok(());
        }
        let tab_size = indent_options(self.db).tab_size.max(1) as usize;
        let (line, column) = logical_position(text, usize::from(editor.caret_offset()), tab_size);
        let whole_lines = (start == 0 || text.as_bytes()[start - 1] == b'\n')
            && (end == text.len() || end > 0 && text.as_bytes()[end - 1] == b'\n');
        let range = edit_document(editor, |document| {
            RsCommenter.insert_block_comment(size(start), size(end), document, Some(&self.state))
        })?;
        editor.set_selection(range.start(), range.end());
        let (line, column) = if whole_lines {
            (line + 1, column)
        } else {
            let prefix_len = self.prefix.len() + usize::from(BLOCK_COMMENT_ADD_SPACE);
            (line, column + prefix_len)
        };
        let offset = logical_position_to_offset(editor.text(), line, column, tab_size);
        editor.move_caret_to_offset(size(offset));
        Ok(())
    }
}

/// `CommentByBlockComment`: removes the block comment the selection or the caret is in, or
/// wraps the selection in a block comment, inserting an empty one at the caret without a
/// selection.
pub fn comment_by_block_comment(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    commit(db, editor)?;
    let file =
        RsFileBase::from_file_id(db, editor.file_id()).ok_or_else(|| failed("not a Rust file"))?;
    let selection = editor
        .selection_range()
        .unwrap_or_else(|| TextRange::empty(editor.caret_offset()));
    let (start, end) = (selection.start(), selection.end());
    let state = RsCommenter.create_block_commenting_state(start, end, editor.document(), &file);
    let prefix = RsCommenter.block_comment_prefix_at(start, editor.document(), &state);
    let suffix = RsCommenter.block_comment_suffix_at(end, editor.document(), &state);
    let commenting = BlockCommenting {
        db,
        state,
        prefix,
        suffix,
    };

    match commenting.commented_range(editor, start, end) {
        Some(commented) => {
            let (start, end) = if editor.has_selection() {
                (start, end)
            } else {
                (commented.start(), commented.end())
            };
            let (comment_start, comment_end) = (commented.start(), commented.end());
            if (comment_start < start || comment_start >= end)
                && (comment_end <= start || comment_end > end)
            {
                commenting.comment_range(editor, usize::from(start), usize::from(end))?;
            } else {
                edit_document(editor, |document| {
                    RsCommenter.uncomment_block_comment(
                        commented.start(),
                        commented.end(),
                        document,
                        Some(&commenting.state),
                    )
                })?;
            }
        }
        None if start == end => {
            let (comment, caret_shift) = if BLOCK_COMMENT_ADD_SPACE {
                (format!("{prefix}  {suffix}"), prefix.len() + 1)
            } else {
                (format!("{prefix}{suffix}"), prefix.len())
            };
            editor
                .insert_string(start, &comment)
                .map_err(|error| failed(format!("cannot edit the document: {error:?}")))?;
            editor.move_caret_to_offset(start + size(caret_shift));
        }
        None => commenting.comment_range(editor, usize::from(start), usize::from(end))?,
    }
    commit(db, editor)
}
