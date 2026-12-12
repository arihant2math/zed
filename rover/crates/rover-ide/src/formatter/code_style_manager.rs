//! Reformatting of Rust code the way IntelliJ's `CodeStyleManager.reformatText` runs the Rust
//! formatter: the pre-format processors, the formatting model and the post-format processors,
//! each working on the text left by the previous step.

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_db::edit::PsiTransactionError;
use rover_syntax::parser::parse_file;
use rover_syntax::text_edit::{Indel, TextEdit, TextEditError};

use crate::formatter::processors::{
    RsMatchArmCommaFormatProcessor, RsStatementSemicolonFormatProcessor,
    RsTrailingCommaFormatProcessor,
};
use crate::formatter::{CodeStyleSettings, CodeStyleSettingsExt, RsFormattingModelBuilder};
use crate::framework::action::ActionContext;
use crate::framework::{Editor, format_ranges};

/// Reformats `range` of the editor text (the whole text if `None`). Edits only touch the
/// characters that change, so the caret and markers in unchanged text stay in place.
pub fn reformat_editor(
    editor: &mut Editor,
    range: Option<TextRange>,
    settings: &CodeStyleSettings,
) -> Result<(), TextEditError> {
    let mut range = range.unwrap_or_else(|| TextRange::up_to(TextSize::of(editor.text())));

    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    let (new_range, edit) = RsMatchArmCommaFormatProcessor.process(&root, range, settings.rust());
    apply_minimized(editor, &edit)?;
    range = new_range;

    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    let (new_range, edit) =
        RsStatementSemicolonFormatProcessor.process(&root, range, settings.rust());
    apply_minimized(editor, &edit)?;
    range = new_range;

    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    let model = RsFormattingModelBuilder.create_model(&root, settings);
    let edit = format_ranges(&*model, editor.text(), &[range], settings.common_settings());
    let delta: i64 = edit
        .iter()
        .map(|indel| indel.insert.len() as i64 - i64::from(u32::from(indel.delete.len())))
        .sum();
    apply_minimized(editor, &edit)?;
    range = range.grown(delta);

    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    let (_, edit) = RsTrailingCommaFormatProcessor.process_text(&root, range, settings.rust());
    let changed = changed_ranges(&edit);
    apply_minimized(editor, &edit)?;
    if changed.is_empty() {
        return Ok(());
    }

    // PSI changes mark the whitespace around them for reformatting, so the whitespace left
    // next to a removed comma follows the code style again.
    let root = parse_file(editor.text(), editor.file_id()).syntax_node();
    let model = RsFormattingModelBuilder.create_model(&root, settings);
    let edit = format_ranges(&*model, editor.text(), &changed, settings.common_settings());
    apply_minimized(editor, &edit)
}

/// The ranges of the text inserted by `edit` in the edited text.
fn changed_ranges(edit: &TextEdit) -> Vec<TextRange> {
    let mut delta = 0i64;
    edit.iter()
        .map(|indel| {
            let start = TextSize::new((i64::from(u32::from(indel.delete.start())) + delta) as u32);
            delta += indel.insert.len() as i64 - i64::from(u32::from(indel.delete.len()));
            TextRange::at(start, TextSize::of(indel.insert.as_str()))
        })
        .collect()
}

fn apply_minimized(editor: &mut Editor, edit: &TextEdit) -> Result<(), TextEditError> {
    if edit.is_empty() {
        return Ok(());
    }
    let text = editor.text();
    let mut builder = TextEdit::builder();
    for indel in edit.iter() {
        let (delete, insert) = minimize_indel(&text[indel.delete], indel);
        builder.replace(delete, insert);
    }
    editor.apply_edit(&builder.finish()?)
}

/// The edit reformatting `ranges` of the file `file_id` as committed to `db` with the default
/// code style, `None` if the file has no Rust syntax tree.
pub(crate) fn reformat_edit(
    db: &RoverDb,
    file_id: FileId,
    ranges: &[TextRange],
) -> Option<TextEdit> {
    let (Some(root), Some(text)) = (db.rust_syntax(file_id), db.file_text(file_id)) else {
        return None;
    };
    let settings = CodeStyleSettings::default();
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    Some(format_ranges(
        &*model,
        &text,
        ranges,
        settings.common_settings(),
    ))
}

/// Reformats `range` of the file `file_id` and commits the result.
pub(crate) fn reformat_range(
    ctx: &mut ActionContext<'_>,
    file_id: FileId,
    range: TextRange,
) -> Result<(), PsiTransactionError> {
    let Some(edit) = reformat_edit(ctx.db, file_id, &[range]) else {
        return Ok(());
    };
    ctx.transaction.add_file_edit(file_id, edit)?;
    ctx.commit()
}

/// Reindents the line containing `offset` according to the code style, leaving the rest of the
/// text alone, IntelliJ's `CodeStyleManager.adjustLineIndent`.
pub fn adjust_line_indent(
    db: &RoverDb,
    editor: &mut Editor,
    offset: TextSize,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return Ok(());
    };
    let text = editor.text();
    let offset = usize::from(offset);
    let line_start = text[..offset].rfind('\n').map_or(0, |newline| newline + 1);
    let indent_end = line_start
        + text[line_start..]
            .find(|c: char| c != ' ' && c != '\t')
            .unwrap_or(text.len() - line_start);
    let line_range = TextRange::new(
        TextSize::new(line_start as u32),
        TextSize::new(indent_end.max(offset) as u32),
    );

    let settings = CodeStyleSettings::default();
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, text, &[line_range], settings.common_settings());
    let indent_range = TextRange::new(line_range.start(), TextSize::new(indent_end as u32));
    let Some(indel) = edit.iter().find(|indel| {
        indel.delete.end() == indent_range.end() && indel.delete.start() <= indent_range.start()
    }) else {
        return Ok(());
    };
    let Some(new_break) = indel.insert.rfind('\n') else {
        return Ok(());
    };
    let new_indent = &indel.insert[new_break + 1..];
    if text[indent_range] != *new_indent {
        let (delete, insert) = minimize_indel(
            &text[indent_range],
            &Indel::replace(indent_range, new_indent.to_owned()),
        );
        editor.replace_string(delete, &insert)?;
        editor.commit(db)?;
    }
    Ok(())
}

/// `indel` without the common prefix and suffix of the replaced and the inserted text.
pub(crate) fn minimize_indel(old: &str, indel: &Indel) -> (TextRange, String) {
    let new = indel.insert.as_str();
    let prefix = old
        .chars()
        .zip(new.chars())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(c, _)| c.len_utf8())
        .sum::<usize>();
    let start = indel.delete.start() + TextSize::of(&old[..prefix]);
    let deleted = TextRange::new(
        start,
        start + TextSize::of(&old[prefix..old.len() - suffix]),
    );
    (deleted, new[prefix..new.len() - suffix].to_owned())
}
