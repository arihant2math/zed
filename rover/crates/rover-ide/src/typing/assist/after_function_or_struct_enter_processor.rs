//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/assist/AfterFunctionOrStructEnterProcessor.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsStructItem};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::text_edit::TextEditError;

use crate::formatter::RsFormattingModelBuilder;
use crate::framework::editor::Editor;
use crate::framework::{FormattingModel, IndentData, IndentOptions};
use crate::typing::assist::FixEnterProcessor;
use crate::typing::assist::rs_smart_enter_processor::{code_style_settings, commit_editor};
use crate::utils::text::{BLANKS, shift_backward, shift_forward, text_size};

pub struct AfterFunctionOrStructEnterProcessor;

impl FixEnterProcessor for AfterFunctionOrStructEnterProcessor {
    fn do_enter(
        &self,
        db: &RoverDb,
        at_caret: &SyntaxElement,
        _file: &RsFile,
        editor: &mut Editor,
        modified: bool,
    ) -> bool {
        if !modified {
            return false;
        }

        let Some(parent) = at_caret.parent() else {
            return false;
        };
        if !RsFunction::can_cast(parent.kind()) && !RsStructItem::can_cast(parent.kind()) {
            return false;
        }
        let element_end_offset = parent.text_range().end() - TextSize::new(2);
        editor.move_caret_to_offset(element_end_offset);
        self.plain_enter(db, editor);
        modified
    }

    fn plain_enter(&self, db: &RoverDb, editor: &mut Editor) {
        enter(db, editor)
    }
}

/// Runs the Enter action of the editor, IntelliJ's `IdeActions.ACTION_EDITOR_ENTER`: breaks the
/// line at the caret and indents the new line, putting the closing brace of a pair of braces
/// around the caret on a line of its own.
pub(super) fn enter(db: &RoverDb, editor: &mut Editor) {
    if let Err(error) = try_enter(db, editor) {
        tracing::error!("cannot break the line: {error}");
    }
}

fn try_enter(db: &RoverDb, editor: &mut Editor) -> Result<(), TextEditError> {
    if let Some(selection) = editor.selection_range() {
        editor.delete_string(selection)?;
        editor.move_caret_to_offset(selection.start());
    }
    editor.remove_selection();
    commit_editor(db, editor);

    let caret = u32::from(editor.caret_offset()) as usize;
    let braces = braces_around(db, editor, caret);
    let line_start = match braces {
        Some((open, close)) => {
            let range = TextRange::new(text_size(open + 1), text_size(close));
            editor.replace_string(range, "\n\n")?;
            open + 2
        }
        None => {
            editor.insert_string(text_size(caret), "\n")?;
            caret + 1
        }
    };
    editor.move_caret_to_offset(text_size(line_start));
    if let Err(error) = editor.commit(db) {
        tracing::error!("cannot commit the document: {error}");
        return Ok(());
    }
    adjust_line_indents(db, editor, line_start, braces.is_some())
}

/// The offsets of the braces `{}`, `()` or `[]` around the caret, if only blanks are between the
/// caret and them and they are not in the same token, IntelliJ's `EnterBetweenBracesHandler`.
fn braces_around(db: &RoverDb, editor: &Editor, caret: usize) -> Option<(usize, usize)> {
    let text = editor.text();
    let open = shift_backward(text, caret.checked_sub(1)?, BLANKS)?;
    let close = shift_forward(text, caret, BLANKS);
    let bytes = text.as_bytes();
    let is_pair = matches!(
        (bytes[open], bytes.get(close)?),
        (b'(', b')') | (b'{', b'}') | (b'[', b']')
    );
    if !is_pair {
        return None;
    }
    let root = db.rust_syntax(editor.file_id())?;
    let token_at = |offset| root.token_at_offset(text_size(offset)).right_biased();
    (token_at(open) != token_at(close)).then_some((open, close))
}

/// Indents the line starting at `line_start`, the one of the caret, and the next line if the
/// Enter broke a pair of braces, IntelliJ's `CodeStyleManager.adjustLineIndent`.
fn adjust_line_indents(
    db: &RoverDb,
    editor: &mut Editor,
    line_start: usize,
    between_braces: bool,
) -> Result<(), TextEditError> {
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return Ok(());
    };
    let text = editor.text().to_owned();
    let settings = code_style_settings();
    let block = RsFormattingModelBuilder.create_model(&root, &settings);
    let model = FormattingModel::new(&*block, &text, settings.common_settings());
    let options = &settings.common_settings().indent_options;

    let mut starts = vec![line_start];
    if between_braces {
        starts.push(line_start + 1);
    }
    let indents: Vec<String> = starts
        .iter()
        .map(|&start| line_indent(&model, &root, &text, start, options))
        .collect();
    for (&start, indent) in starts.iter().zip(&indents).rev() {
        let end = shift_forward(&text, start, BLANKS);
        if text[start..end] != **indent {
            let range = TextRange::new(text_size(start), text_size(end));
            editor.replace_string(range, indent)?;
        }
    }
    editor.move_caret_to_offset(text_size(line_start + indents[0].len()));
    if let Err(error) = editor.commit(db) {
        tracing::error!("cannot commit the document: {error}");
    }
    Ok(())
}

fn line_indent(
    model: &FormattingModel<'_>,
    root: &SyntaxNode,
    text: &str,
    line_start: usize,
    options: &IndentOptions,
) -> String {
    let first = shift_forward(text, line_start, BLANKS);
    closing_bracket_indent(root, text, first).unwrap_or_else(|| {
        render_indent(options, model.indent_for_new_line_at(text_size(line_start)))
    })
}

/// The indent of the line a closing bracket at `offset` starts the line with: the one of the
/// line of the element's opening bracket.
fn closing_bracket_indent(root: &SyntaxNode, text: &str, offset: usize) -> Option<String> {
    if !matches!(text.as_bytes().get(offset)?, b'}' | b')' | b']') {
        return None;
    }
    let token = root.token_at_offset(text_size(offset)).right_biased()?;
    if token.text().len() != 1 {
        return None;
    }
    let opener = token.parent()?.first_token()?;
    let opener_start = u32::from(opener.text_range().start()) as usize;
    let line_start = text[..opener_start]
        .rfind('\n')
        .map_or(0, |index| index + 1);
    Some(text[line_start..shift_forward(text, line_start, BLANKS)].to_owned())
}

fn render_indent(options: &IndentOptions, indent: IndentData) -> String {
    let indent_spaces = indent.indent_spaces.max(0);
    let (tabs, spaces) = if options.use_tab_character {
        let tab_size = options.tab_size.max(1) as i32;
        (
            indent_spaces / tab_size,
            indent_spaces % tab_size + indent.spaces,
        )
    } else {
        (0, indent_spaces + indent.spaces)
    };
    let mut result = "\t".repeat(tabs as usize);
    result.push_str(&" ".repeat(spaces.max(0) as usize));
    result
}
