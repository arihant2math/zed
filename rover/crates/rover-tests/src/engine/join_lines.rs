//! The `EditorJoinLines` action, IntelliJ's `JoinLinesHandler`, driving the Rust raw and
//! non-raw join lines handlers.

use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_ide::actions::{RsJoinLinesHandler, RsJoinRawLinesHandler};
use rover_ide::formatter::code_style_manager::adjust_line_indent;
use rover_ide::formatter::settings::RsCodeStyleSettings;
use rover_ide::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use rover_ide::framework::{
    CommonCodeStyleSettings, Editor, RangeMarker, RangeMarkerId, find_element_at, format_ranges,
};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::parser::parse_file;
use rover_syntax::token_type::{RS_COMMENTS, RS_DOC_COMMENTS};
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

fn line_number(text: &str, offset: usize) -> usize {
    text[..offset].matches('\n').count()
}

/// `StringUtil.skipWhitespaceBackward`.
fn skip_whitespace_backward(text: &str, mut offset: usize) -> usize {
    let bytes = text.as_bytes();
    while offset > 0 && matches!(bytes[offset - 1], b' ' | b'\t') {
        offset -= 1;
    }
    offset
}

/// `StringUtil.skipWhitespaceForward`.
fn skip_whitespace_forward(text: &str, mut offset: usize) -> usize {
    let bytes = text.as_bytes();
    while offset < bytes.len() && matches!(bytes[offset], b' ' | b'\t') {
        offset += 1;
    }
    offset
}

/// `CharArrayUtil.shiftForward(text, offset, max, " \t\n")`.
fn shift_forward(text: &str, mut offset: usize, max: usize) -> usize {
    let bytes = text.as_bytes();
    while offset < max && matches!(bytes[offset], b' ' | b'\t' | b'\n') {
        offset += 1;
    }
    offset
}

fn commit(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map(drop)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))
}

/// The comment at `offset`, `PsiTreeUtil.getParentOfType(element, PsiComment, false)`: the
/// comment token itself, or the doc comment containing a leaf of its contents.
fn comment_at(db: &RoverDb, editor: &Editor, offset: usize) -> Option<(SyntaxKind, TextRange)> {
    let root = db.rust_syntax(editor.file_id())?;
    let token = find_element_at(&root, size(offset))?;
    let (kind, range) = if RS_COMMENTS.contains(token.kind()) {
        (token.kind(), token.text_range())
    } else {
        let comment = token
            .parent_ancestors()
            .find(|it| RS_DOC_COMMENTS.contains(it.kind()))?;
        (comment.kind(), comment.text_range())
    };
    SyntaxKind::from_raw(kind).map(|kind| (kind, range))
}

struct JoinLineProcessor<'a> {
    db: &'a RoverDb,
    line: usize,
    caret_restore: Option<TextSize>,
}

impl JoinLineProcessor<'_> {
    /// Turns `// comments` ending joined lines into `/* comments */`.
    fn convert_end_comments(&mut self, editor: &mut Editor, line_count: usize) -> HookResult<()> {
        let text = editor.text().to_owned();
        let mut end_comments = Vec::new();
        for i in 0..line_count {
            let line = self.line + i;
            let last_non_space = skip_whitespace_backward(&text, line_end(&text, line));
            if last_non_space <= line_start(&text, line) {
                continue;
            }
            let Some(comment) = comment_at(self.db, editor, last_non_space - 1) else {
                continue;
            };
            let next_start = shift_forward(&text, line_start(&text, line + 1), text.len());
            let next_is_line_comment = comment_at(self.db, editor, next_start)
                .is_some_and(|(kind, _)| kind == SyntaxKind::EOL_COMMENT);
            if next_start < text.len()
                && line_number(&text, next_start) <= self.line + line_count
                && !next_is_line_comment
            {
                end_comments.push(comment);
            }
        }
        for (kind, range) in end_comments.into_iter().rev() {
            if kind != SyntaxKind::EOL_COMMENT {
                continue;
            }
            let comment = &editor.text()[usize::from(range.start())..usize::from(range.end())];
            let mut body = comment.trim_start_matches("//").replace("*/", "* /");
            if body.starts_with(' ') && !body.ends_with(' ') {
                body.push(' ');
            }
            editor
                .replace_string(range, &format!("/*{body}*/"))
                .map_err(|error| failed(format!("cannot convert a comment: {error}")))?;
        }
        commit(self.db, editor)
    }

    /// Joins lines with the raw joiners; returns the number of lines left to join.
    fn process_raw_joiners(&mut self, editor: &mut Editor, line_count: usize) -> HookResult<usize> {
        let mut start_line = self.line;
        let mut before_lines = line_count_of(editor);
        let mut final_line = self.line + line_count;
        let mut final_offset = line_end(editor.text(), final_line);
        while start_line < final_line {
            let text = editor.text().to_owned();
            let line_end_offset = line_end(&text, start_line);
            let start = skip_whitespace_backward(&text, line_end_offset);
            let end = shift_forward(&text, line_end_offset, final_offset);
            let lines_to_join = line_number(&text, end) - start_line;
            let mut joined = None;
            if end < final_offset && start > 0 && text.as_bytes()[start - 1] != b'\n' {
                joined = RsJoinRawLinesHandler.try_join_raw_lines(
                    self.db,
                    editor,
                    size(start),
                    size(end),
                );
            }
            match joined {
                None => start_line += lines_to_join.max(1),
                Some(offset) => {
                    self.caret_restore = Some(offset.min(TextSize::of(editor.text())));
                    commit(self.db, editor)?;
                    let after_lines = line_count_of(editor);
                    if after_lines >= before_lines && self.line == start_line {
                        self.line += 1;
                        start_line += 1;
                    } else {
                        final_line = final_line
                            .saturating_sub((before_lines.saturating_sub(after_lines)).max(1));
                    }
                    before_lines = after_lines;
                    if final_line >= start_line {
                        final_offset = line_end(editor.text(), final_line);
                    }
                }
            }
        }
        Ok(start_line - self.line)
    }

    fn remove_line_breaks(
        &mut self,
        editor: &mut Editor,
        line_count: usize,
    ) -> HookResult<Vec<RangeMarkerId>> {
        let mut markers = Vec::new();
        for _ in 0..line_count {
            let text = editor.text().to_owned();
            if self.line + 1 >= line_count_of_text(&text) {
                break;
            }
            let line_end_offset = line_end(&text, self.line);
            let first_non_space_next =
                skip_whitespace_forward(&text, line_start(&text, self.line + 1));
            let last_non_space = skip_whitespace_backward(&text, line_end_offset);
            let start = line_start(&text, self.line);
            if last_non_space == start {
                editor
                    .delete_string(TextRange::new(size(start), size(first_non_space_next)))
                    .map_err(|error| failed(format!("cannot join lines: {error}")))?;
                commit(self.db, editor)?;
                let offset = if self.line == 0 {
                    0
                } else {
                    line_start(editor.text(), self.line)
                };
                adjust_line_indent(self.db, editor, size(offset))
                    .map_err(|error| failed(format!("cannot adjust the indent: {error}")))?;
                let text = editor.text();
                let indent = offset
                    + text[offset..]
                        .find(|c: char| c != ' ' && c != '\t')
                        .unwrap_or(text.len() - offset);
                self.caret_restore.get_or_insert(size(indent));
                continue;
            }
            editor
                .delete_string(TextRange::at(size(line_end_offset), TextSize::new(1)))
                .map_err(|error| failed(format!("cannot join lines: {error}")))?;
            markers.push(editor.add_range_marker(
                RangeMarker::new(TextRange::empty(size(line_end_offset))).greedy(true, true),
            ));
        }
        markers.reverse();
        commit(self.db, editor)?;
        Ok(markers)
    }

    fn process_non_raw_joiners(
        &mut self,
        editor: &mut Editor,
        markers: Vec<RangeMarkerId>,
    ) -> HookResult<Vec<RangeMarkerId>> {
        let mut unprocessed = Vec::new();
        for marker in markers {
            let Some(range) = editor.marker_range(marker) else {
                continue;
            };
            let text = editor.text().to_owned();
            let line_end_offset = usize::from(range.start());
            let start = skip_whitespace_backward(&text, line_end_offset).saturating_sub(1);
            let end = skip_whitespace_forward(&text, line_end_offset);
            commit(self.db, editor)?;
            let joined = RsJoinLinesHandler
                .try_join_lines(self.db, editor, size(start), size(end))
                .or_else(|| {
                    RsJoinRawLinesHandler.try_join_lines(self.db, editor, size(start), size(end))
                });
            match joined {
                Some(offset) => {
                    commit(self.db, editor)?;
                    self.caret_restore
                        .get_or_insert(offset.min(TextSize::of(editor.text())));
                }
                None => unprocessed.push(marker),
            }
        }
        Ok(unprocessed)
    }

    fn adjust_white_space(
        &mut self,
        editor: &mut Editor,
        markers: &[RangeMarkerId],
    ) -> HookResult<()> {
        let text = editor.text().to_owned();
        let spaces: Vec<Option<usize>> = markers
            .iter()
            .map(|marker| {
                let range = editor.marker_range(*marker)?;
                let end = skip_whitespace_forward(&text, usize::from(range.start()));
                Some(if end >= text.len() || text.as_bytes()[end] == b'\n' {
                    0
                } else {
                    spacing_before(&text, editor, usize::from(range.start()), end)
                })
            })
            .collect();
        for (marker, spaces) in markers.iter().zip(spaces) {
            let (Some(range), Some(spaces)) = (editor.marker_range(*marker), spaces) else {
                continue;
            };
            let text = editor.text().to_owned();
            let line_end_offset = usize::from(range.start());
            let start = skip_whitespace_backward(&text, line_end_offset) as isize - 1;
            let end = skip_whitespace_forward(&text, line_end_offset);
            let replace_start = if start == line_end_offset as isize {
                line_end_offset
            } else {
                (start + 1) as usize
            };
            self.caret_restore.get_or_insert(size(replace_start));
            editor
                .replace_string(
                    TextRange::new(size(replace_start), size(end)),
                    &" ".repeat(spaces),
                )
                .map_err(|error| failed(format!("cannot join lines: {error}")))?;
        }
        commit(self.db, editor)
    }
}

fn line_count_of(editor: &Editor) -> usize {
    line_count_of_text(editor.text())
}

fn line_count_of_text(text: &str) -> usize {
    line_count(text)
}

/// `FormatterEx.getSpacingForBlockAtOffset`: the number of spaces the formatter puts before the
/// block starting at `end` when the whitespace from `line_end` to it is joined into one line.
fn spacing_before(text: &str, editor: &Editor, line_end: usize, end: usize) -> usize {
    let start = skip_whitespace_backward(text, line_end);
    let joined = format!("{} {}", &text[..start], &text[end..]);
    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
    let root = parse_file(&joined, editor.file_id()).syntax_node();
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let range = TextRange::at(size(start), TextSize::new(1));
    let formatted =
        format_ranges(&*model, &joined, &[range], settings.common_settings()).apply(&joined);
    let whitespace: String = formatted[start..]
        .chars()
        .take_while(|c| c.is_whitespace())
        .collect();
    if whitespace.contains('\n') {
        1
    } else {
        whitespace.len()
    }
}

/// `JoinLinesHandler.doExecute` for the caret or the selected lines.
pub fn join_lines(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    commit(db, editor)?;
    let text = editor.text().to_owned();
    let caret = usize::from(editor.caret_offset());
    let selection = editor.selection_range();
    let (start_line, mut end_line) = match selection {
        Some(selection) => (
            line_number(&text, usize::from(selection.start())),
            line_number(&text, usize::from(selection.end())),
        ),
        None => (line_number(&text, caret), line_number(&text, caret) + 1),
    };
    if let Some(selection) = selection
        && line_start(&text, end_line) == usize::from(selection.end())
    {
        end_line -= 1;
    }
    if end_line >= line_count(&text) {
        return Ok(());
    }
    let line_count = end_line - start_line;
    let mut processor = JoinLineProcessor {
        db,
        line: start_line,
        caret_restore: None,
    };
    processor.convert_end_comments(editor, line_count)?;
    let remaining = processor.process_raw_joiners(editor, line_count)?;
    let markers = processor.remove_line_breaks(editor, remaining)?;
    let unprocessed = processor.process_non_raw_joiners(editor, markers)?;
    processor.adjust_white_space(editor, &unprocessed)?;
    if let Some(selection) = editor.selection_range() {
        editor.move_caret_to_offset(selection.end());
    } else if let Some(offset) = processor.caret_restore {
        editor.move_caret_to_offset(offset);
        editor.remove_selection();
    }
    commit(db, editor)
}
