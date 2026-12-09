//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/RsTypedHandler.kt

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::{self, COLONCOLON, FLOAT_LITERAL, INTEGER_LITERAL};
use rover_syntax::generated::SyntaxKind::{DOT_EXPR, STRING_LITERAL, WHITE_SPACE};
use rover_syntax::generated::nodes::RsPat;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::action::find_element_at;
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::typing::utils::TypedHandlerResult;

/// Whether a scheduled popup is still wanted once the document is committed, given the
/// committed file.
pub type AutoPopupCondition = Box<dyn Fn(&RoverDb, &RsFile) -> bool + Send + Sync>;

/// A popup to show after a char is typed, a request to IntelliJ's `AutoPopupController`.
pub enum AutoPopupRequest {
    /// Basic completion, shown if the condition holds.
    Completion(AutoPopupCondition),
    /// Parameter info of the call or struct literal at the caret.
    ParameterInfo,
}

impl std::fmt::Debug for AutoPopupRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AutoPopupRequest::Completion(_) => f.write_str("Completion"),
            AutoPopupRequest::ParameterInfo => f.write_str("ParameterInfo"),
        }
    }
}

/// Reindents a method call `.` typed at the start of a line and schedules completion and
/// parameter info popups after chars that start something completable.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsTypedHandler;

impl RsTypedHandler {
    /// Called after `c` was inserted at the caret of `editor`.
    pub fn char_typed(&self, db: &RoverDb, c: char, editor: &mut Editor) -> TypedHandlerResult {
        let Some(file) = RsFile::from_file_id(db, editor.file_id()) else {
            return TypedHandlerResult::Continue;
        };
        if c != '.' {
            return TypedHandlerResult::Continue;
        }

        let offset = editor.caret_offset();
        if let Err(error) = editor.commit(db) {
            tracing::error!("cannot commit the document: {error}");
            return TypedHandlerResult::Continue;
        }
        if self.indent_dot_if_needed(db, editor, &file, offset) {
            return TypedHandlerResult::Stop;
        }

        TypedHandlerResult::Continue
    }

    /// Adjusts the indent of the line of a `.` of a dot expression at `offset` that starts the
    /// line. Returns whether the line was reindented.
    fn indent_dot_if_needed(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        file: &RsFile,
        offset: TextSize,
    ) -> bool {
        let root = file.syntax_node(db);
        let Some(curr_element) =
            find_element_at(root.syntax(), offset.saturating_sub(TextSize::new(1)))
        else {
            return false;
        };
        let Some(prev_leaf) = curr_element.prev_token() else {
            return false;
        };
        if prev_leaf.kind() != WHITE_SPACE.raw() || !prev_leaf.text().contains('\n') {
            return false;
        }
        if curr_element
            .parent()
            .is_none_or(|parent| parent.kind() != DOT_EXPR.raw())
        {
            return false;
        }
        let curr_element_length = TextSize::of(curr_element.text());
        let Some(line_offset) = offset.checked_sub(curr_element_length) else {
            return false;
        };
        if let Err(error) = adjust_line_indent(db, editor, line_offset) {
            tracing::error!("cannot adjust the line indent: {error}");
        }
        true
    }

    /// Called before `char_typed` is inserted at the caret of `editor`. Returns the popup to
    /// schedule, whose condition is checked once the typed char is committed, if any.
    pub fn check_auto_popup(
        &self,
        db: &RoverDb,
        char_typed: char,
        editor: &Editor,
    ) -> (TypedHandlerResult, Option<AutoPopupRequest>) {
        if RsFile::from_file_id(db, editor.file_id()).is_none() {
            return (TypedHandlerResult::Continue, None);
        }

        let offset = editor.caret_offset();
        let text = editor.text();
        let before_caret = &text[..usize::from(offset)];

        // `:` is typed right after `:`
        if char_typed == ':' && before_caret.ends_with(':') {
            let request = AutoPopupRequest::Completion(Box::new(move |db, file| {
                leaf_kind_at(db, file, offset.saturating_sub(TextSize::new(1))) == Some(COLONCOLON)
            }));
            return (TypedHandlerResult::Stop, Some(request));
        }

        // `|` is typed after `(` or `,` or `=` (ignoring whitespace) - perform lambda expr completion
        if char_typed == '|' {
            let before_whitespace = before_caret.trim_end_matches([' ', '\n']);
            if before_whitespace.ends_with(['(', ',', '=']) {
                let request = AutoPopupRequest::Completion(Box::new(move |db, file| {
                    let root = file.syntax_node(db);
                    find_element_at(root.syntax(), offset)
                        .and_then(|leaf| leaf.parent())
                        .is_none_or(|parent| !RsPat::can_cast(parent.kind()))
                }));
                return (TypedHandlerResult::Stop, Some(request));
            }
        }

        // struct literal `Foo {/*caret*/}`
        if char_typed == '{' {
            return (
                TypedHandlerResult::Stop,
                Some(AutoPopupRequest::ParameterInfo),
            );
        }

        if matches!(char_typed, 'i' | 'u' | 'f') {
            let request = AutoPopupRequest::Completion(Box::new(move |db, file| {
                matches!(
                    leaf_kind_at(db, file, offset),
                    Some(INTEGER_LITERAL | FLOAT_LITERAL)
                )
            }));
            return (TypedHandlerResult::Continue, Some(request));
        }

        if char_typed == '%' {
            let request = AutoPopupRequest::Completion(Box::new(move |db, file| {
                leaf_kind_at(db, file, offset) == Some(STRING_LITERAL)
            }));
            return (TypedHandlerResult::Continue, Some(request));
        }

        (TypedHandlerResult::Continue, None)
    }
}

fn leaf_kind_at(db: &RoverDb, file: &RsFile, offset: TextSize) -> Option<SyntaxKind> {
    let root = file.syntax_node(db);
    let leaf = find_element_at(root.syntax(), offset)?;
    SyntaxKind::from_raw(leaf.kind())
}

/// Reindents the line containing `offset` according to the code style, leaving the rest of the
/// text alone, IntelliJ's `CodeStyleManager.adjustLineIndent`.
fn adjust_line_indent(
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

    let settings = CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    );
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
        editor.replace_string(indent_range, new_indent)?;
        editor.commit(db)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    #[test]
    fn indents_dot_typed_at_line_start() {
        let db = RoverDb::default();
        let text = "fn f() {\n    foo\n.bar();\n}\n";
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), text).clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let mut editor = Editor::for_file(&db, file_id).unwrap();
        editor.move_caret_to_offset(TextSize::new(18));
        let result = RsTypedHandler.char_typed(&db, '.', &mut editor);
        assert_eq!(result, TypedHandlerResult::Stop);
        assert_eq!(editor.text(), "fn f() {\n    foo\n            .bar();\n}\n");
        assert_eq!(editor.caret_offset(), TextSize::new(30));
    }

    #[test]
    fn schedules_popups() {
        let db = RoverDb::default();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(Change::new().set_file_text(path.clone(), "f(").clone())
            .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let mut editor = Editor::for_file(&db, file_id).unwrap();
        editor.move_caret_to_offset(TextSize::new(2));
        let (result, request) = RsTypedHandler.check_auto_popup(&db, '|', &editor);
        assert_eq!(result, TypedHandlerResult::Stop);
        assert!(matches!(request, Some(AutoPopupRequest::Completion(_))));
        let (result, request) = RsTypedHandler.check_auto_popup(&db, '{', &editor);
        assert_eq!(result, TypedHandlerResult::Stop);
        assert!(matches!(request, Some(AutoPopupRequest::ParameterInfo)));
        let (result, request) = RsTypedHandler.check_auto_popup(&db, 'x', &editor);
        assert_eq!(result, TypedHandlerResult::Continue);
        assert!(request.is_none());
    }
}
