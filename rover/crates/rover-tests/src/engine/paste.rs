//! `EditorCopy` and `EditorPaste`: the platform `CopyHandler` and `PasteHandler` running the Rust
//! copy-paste post-processors.

use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_db::RoverDb;
use rover_ide::formatter::code_style_manager::adjust_line_indent;
use rover_ide::framework::{Editor, RangeMarkerId};
use rover_ide::typing::paste::{
    CopyPastePostProcessor, RsConvertJsonToStructCopyPasteProcessor, RsImportCopyPasteProcessor,
    Transferable,
};
use rover_test_harness::hooks::{HookError, HookResult};

fn failed(message: impl std::fmt::Display) -> HookError {
    HookError::Failed(message.to_string())
}

fn commit(db: &RoverDb, editor: &mut Editor) -> HookResult<()> {
    editor
        .commit(db)
        .map(drop)
        .map_err(|error| failed(format!("cannot commit the editor: {error}")))
}

/// A post-processor with the data it extracted from the clipboard, `ProcessorAndData`.
struct ProcessorAndData<P: CopyPastePostProcessor> {
    processor: P,
    data: Vec<P::Data>,
}

/// `CopyAction.copyToClipboard` with `CopyHandler`: copies the selection, or the line at the
/// caret when nothing is selected, with the data the post-processors collect for it.
pub fn copy(db: &RoverDb, editor: &mut Editor) -> HookResult<Transferable> {
    commit(db, editor)?;
    let range = editor
        .selection_range()
        .unwrap_or_else(|| line_at(editor.text(), editor.caret_offset()));
    let (start_offsets, end_offsets) = ([range.start()], [range.end()]);
    let mut contents = Transferable::new(Some(editor.text()[range].to_owned()));
    let json = RsConvertJsonToStructCopyPasteProcessor;
    for data in json.collect_transferable_data(db, editor, &start_offsets, &end_offsets) {
        contents.add_data(data);
    }
    let import = RsImportCopyPasteProcessor;
    for data in import.collect_transferable_data(db, editor, &start_offsets, &end_offsets) {
        contents.add_data(data);
    }
    Ok(contents)
}

/// `Caret.selectLineAtCaret`: the line of `offset` with its line break.
fn line_at(text: &str, offset: TextSize) -> TextRange {
    let offset = usize::from(offset);
    let start = text[..offset].rfind('\n').map_or(0, |index| index + 1);
    let end = text[offset..]
        .find('\n')
        .map_or(text.len(), |index| offset + index + 1);
    TextRange::new(TextSize::new(start as u32), TextSize::new(end as u32))
}

impl<P: CopyPastePostProcessor> ProcessorAndData<P> {
    fn create(processor: P, contents: &Transferable) -> Option<ProcessorAndData<P>> {
        let data = processor.extract_transferable_data(contents);
        (!data.is_empty()).then_some(ProcessorAndData { processor, data })
    }

    fn process(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        bounds: RangeMarkerId,
        caret_offset: TextSize,
        skip_indentation: &mut bool,
    ) {
        self.processor.process_transferable_data(
            db,
            editor,
            bounds,
            caret_offset,
            skip_indentation,
            &self.data,
        );
    }
}

/// `PasteHandler.doPasteAction` with the default `REFORMAT_ON_PASTE` of `INDENT_EACH_LINE`.
pub fn paste(db: &RoverDb, editor: &mut Editor, contents: &Transferable) -> HookResult<()> {
    let Some(text) = contents.text() else {
        return Ok(());
    };
    commit(db, editor)?;
    let json = ProcessorAndData::create(RsConvertJsonToStructCopyPasteProcessor, contents);
    let import = ProcessorAndData::create(RsImportCopyPasteProcessor, contents);
    let text = text.replace("\r\n", "\n").replace('\r', "\n");

    let caret_offset = editor.caret_offset();
    let range = editor
        .selection_range()
        .unwrap_or_else(|| TextRange::empty(caret_offset));
    editor.remove_selection();
    editor
        .replace_string(range, &text)
        .map_err(|error| failed(format!("cannot paste: {error}")))?;
    let pasted = TextRange::at(range.start(), TextSize::of(text.as_str()));
    editor.move_caret_to_offset(pasted.end());
    commit(db, editor)?;
    let bounds = editor.create_range_marker(pasted);

    let mut skip_indentation = false;
    if let Some(json) = &json {
        json.process(db, editor, bounds, caret_offset, &mut skip_indentation);
    }
    if let Some(import) = &import {
        import.process(db, editor, bounds, caret_offset, &mut skip_indentation);
    }
    commit(db, editor)?;

    if let Some(bounds_range) = editor.marker_range(bounds) {
        let pasted_text = &editor.text()[bounds_range];
        let whitespace_only = pasted_text.trim_start_matches([' ', '\n', '\t']).is_empty();
        if !whitespace_only && !skip_indentation {
            indent_each_line(db, editor, bounds_range)?;
        }
    }
    if let Some(bounds_range) = editor.marker_range(bounds) {
        editor.move_caret_to_offset(bounds_range.end());
    }
    editor.dispose_range_marker(bounds);
    Ok(())
}

/// `DefaultTypingActionsExtension.indentEachLine`: adjusts the indent of the lines starting
/// with a token of `range`, leaving a trailing line break of text pasted at a line start alone.
fn indent_each_line(db: &RoverDb, editor: &mut Editor, range: TextRange) -> HookResult<()> {
    let bytes = editor.text().as_bytes();
    let (start, mut end) = (usize::from(range.start()), usize::from(range.end()));
    if start > 0 && end > start + 1 && bytes[end - 1] == b'\n' && bytes[start - 1] == b'\n' {
        end -= 1;
    }
    let line_index = LineIndex::new(editor.text());
    let line_of = |offset: usize| {
        line_index
            .line_col(TextSize::new(offset as u32))
            .map_or(0, |it| it.line)
    };
    let (first_line, last_line) = (line_of(start), line_of(end));
    let range = editor.create_range_marker(TextRange::new(
        TextSize::new(start as u32),
        TextSize::new(end as u32),
    ));
    let result = (first_line..=last_line).try_for_each(|line| {
        let Some(range) = editor.marker_range(range) else {
            return Ok(());
        };
        let text = editor.text();
        let Some(line_start) = line_start(text, line) else {
            return Ok(());
        };
        let token_start = line_start
            + text[line_start..]
                .find(|c| c != ' ' && c != '\t')
                .unwrap_or(text.len() - line_start);
        let token_start_offset = TextSize::new(token_start as u32);
        if token_start == text.len()
            || text.as_bytes()[token_start] == b'\n'
            || token_start_offset < range.start()
            || token_start_offset >= range.end()
        {
            return Ok(());
        }
        adjust_line_indent(db, editor, TextSize::new(line_start as u32))
            .map_err(|error| failed(format!("cannot adjust the indent: {error}")))
    });
    editor.dispose_range_marker(range);
    result
}

fn line_start(text: &str, line: u32) -> Option<usize> {
    if line == 0 {
        return Some(0);
    }
    text.match_indices('\n')
        .nth(line as usize - 1)
        .map(|(index, _)| index + 1)
}
