//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/assist/RsSmartEnterProcessor.kt

use std::cell::Cell;
use std::iter;

use rover_base::text::TextRange;
use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_db::edit::text_diff;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsConstant, RsExternCrateItem, RsFunction, RsMatchArm, RsStructItem, RsTraitAlias,
    RsTypeAlias,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;
use rover_syntax::text_edit::TextEditError;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::{CodeStyleSettings, RsFormattingModelBuilder};
use crate::framework::editor::Editor;
use crate::framework::{CommonCodeStyleSettings, format_ranges};
use crate::typing::assist::after_function_or_struct_enter_processor::enter;
use crate::typing::assist::{
    AfterFunctionOrStructEnterProcessor, AfterSemicolonEnterProcessor, CommaFixer,
    FunctionOrStructFixer, MethodCallFixer, SemicolonFixer,
};

/// A fix of the code at the caret that `P` applies one element after another until the code is
/// complete, IntelliJ's `SmartEnterProcessorWithFixers.Fixer`.
pub trait Fixer<P> {
    fn apply(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        processor: &P,
        element: &SyntaxElement,
    ) -> Result<(), TextEditError>;
}

/// A step that moves the caret to its final position once the fixers are done, IntelliJ's
/// `SmartEnterProcessorWithFixers.FixEnterProcessor`.
pub trait FixEnterProcessor {
    /// Returns `true` if the processor handled the Enter, ending the chain.
    fn do_enter(
        &self,
        db: &RoverDb,
        at_caret: &SyntaxElement,
        file: &RsFile,
        editor: &mut Editor,
        modified: bool,
    ) -> bool;

    fn plain_enter(&self, db: &RoverDb, editor: &mut Editor) {
        plain_enter(db, editor)
    }
}

/// Starts a new line at the caret, IntelliJ's `IdeActions.ACTION_EDITOR_START_NEW_LINE`.
pub fn plain_enter(db: &RoverDb, editor: &mut Editor) {
    let text = editor.text();
    let caret = u32::from(editor.caret_offset()) as usize;
    let line_end = text[caret..]
        .find('\n')
        .map_or(text.len(), |newline| caret + newline);
    editor.move_caret_to_offset(text_offset(line_end));
    enter(db, editor);
}

/// The attempts of the processor exceeded [`RsSmartEnterProcessor::MAX_ATTEMPTS`].
struct TooManyAttempts;

/// Completes the statement at the caret and moves to a new line, IntelliJ's smart enter.
pub struct RsSmartEnterProcessor {
    fixers: Vec<Box<dyn Fixer<RsSmartEnterProcessor>>>,
    enter_processors: Vec<Box<dyn FixEnterProcessor>>,
    first_error_offset: Cell<Option<TextSize>>,
    attempt: u32,
}

impl Default for RsSmartEnterProcessor {
    fn default() -> RsSmartEnterProcessor {
        RsSmartEnterProcessor::new()
    }
}

impl RsSmartEnterProcessor {
    pub const MAX_ATTEMPTS: u32 = 20;

    pub fn new() -> RsSmartEnterProcessor {
        RsSmartEnterProcessor {
            fixers: vec![
                Box::new(MethodCallFixer),
                Box::new(SemicolonFixer),
                Box::new(CommaFixer),
                Box::new(FunctionOrStructFixer),
            ],
            enter_processors: vec![
                Box::new(AfterSemicolonEnterProcessor),
                Box::new(AfterFunctionOrStructEnterProcessor),
                Box::new(PlainEnterProcessor),
            ],
            first_error_offset: Cell::new(None),
            attempt: 0,
        }
    }

    /// Completes the statement at the caret of `editor` and moves the caret. Returns `true` as
    /// the platform does, also if the processor gave up and restored the text.
    pub fn process(&mut self, db: &RoverDb, editor: &mut Editor, file: &RsFile) -> bool {
        self.invoke_processor(db, editor, file, false)
    }

    pub fn process_after_completion(
        &mut self,
        db: &RoverDb,
        editor: &mut Editor,
        file: &RsFile,
    ) -> bool {
        self.invoke_processor(db, editor, file, true)
    }

    fn invoke_processor(
        &mut self,
        db: &RoverDb,
        editor: &mut Editor,
        _file: &RsFile,
        after_completion: bool,
    ) -> bool {
        let text_for_rollback = editor.text().to_owned();
        self.first_error_offset.set(None);
        let result = self.process_attempt(db, editor, 0, after_completion, &text_for_rollback);
        if result.is_err() {
            let rollback = text_diff(editor.text(), &text_for_rollback);
            if let Err(error) = editor.apply_edit(&rollback) {
                tracing::error!("cannot restore the text: {error}");
            }
        }
        commit_editor(db, editor);
        true
    }

    fn process_attempt(
        &mut self,
        db: &RoverDb,
        editor: &mut Editor,
        attempt: u32,
        after_completion: bool,
        original_text: &str,
    ) -> Result<(), TooManyAttempts> {
        if attempt > RsSmartEnterProcessor::MAX_ATTEMPTS {
            return Err(TooManyAttempts);
        }
        self.attempt = attempt;

        commit_editor(db, editor);
        if let Some(offset) = self.first_error_offset.get() {
            editor.move_caret_to_offset(offset);
        }
        self.first_error_offset.set(None);

        let Some(file) = RsFile::from_file_id(db, editor.file_id()) else {
            return Ok(());
        };
        let Some(at_caret) = self.get_statement_at_caret(db, editor, &file) else {
            self.process_default_enter(db, editor);
            return Ok(());
        };

        let mut queue: Vec<SyntaxElement> = at_caret
            .as_node()
            .map(|node| node.children().map(SyntaxElement::Node).collect())
            .unwrap_or_default();
        queue.reverse();
        queue.push(at_caret.clone());

        let mut restart = false;
        'queue: for element in &queue {
            for fixer in &self.fixers {
                if let Err(error) = fixer.apply(db, editor, self, element) {
                    tracing::error!("cannot fix the code at the caret: {error}");
                    return Ok(());
                }
                if editor.document().is_modified() {
                    restart = true;
                    break 'queue;
                }
            }
        }
        if restart {
            return self.process_attempt(db, editor, attempt + 1, after_completion, original_text);
        }

        if let Err(error) = self.do_enter(db, &at_caret, editor, after_completion, original_text) {
            tracing::error!("cannot move the caret: {error}");
        }
        Ok(())
    }

    fn do_enter(
        &self,
        db: &RoverDb,
        at_caret: &SyntaxElement,
        editor: &mut Editor,
        after_completion: bool,
        original_text: &str,
    ) -> Result<(), TextEditError> {
        if let Some(offset) = self.first_error_offset.get() {
            editor.move_caret_to_offset(offset);
            return reformat(db, editor, at_caret.text_range());
        }

        let marker = editor.create_range_marker(at_caret.text_range());
        reformat(db, editor, at_caret.text_range())?;
        commit_editor(db, editor);
        let marker_range = editor.marker_range(marker);
        editor.dispose_range_marker(marker);
        let end_offset = marker_range.map_or_else(|| editor.caret_offset(), TextRange::end);
        let actual_at_caret = marker_range
            .and_then(|range| restore_element_at_caret(db, editor, at_caret.kind(), range));

        let is_modified = |editor: &Editor| editor.text() != original_text;
        if let Some(actual_at_caret) = &actual_at_caret {
            let Some(file) = RsFile::from_file_id(db, editor.file_id()) else {
                return Ok(());
            };
            for processor in &self.enter_processors {
                let modified = is_modified(editor);
                if processor.do_enter(db, actual_at_caret, &file, editor, modified) {
                    return Ok(());
                }
            }
        }

        if !is_modified(editor) && !after_completion {
            if actual_at_caret.is_some() {
                plain_enter(db, editor);
            }
        } else {
            let offset = self.first_error_offset.get().unwrap_or_else(|| {
                actual_at_caret.map_or(end_offset, |element| element.text_range().end())
            });
            editor.move_caret_to_offset(offset);
        }
        Ok(())
    }

    pub fn attempt(&self) -> u32 {
        self.attempt
    }

    /// The offset of the first error a fixer registered, where the caret is placed instead of
    /// at the end of the statement.
    pub fn first_error_offset(&self) -> Option<TextSize> {
        self.first_error_offset.get()
    }

    pub fn register_unresolved_error(&self, offset: TextSize) {
        if self
            .first_error_offset
            .get()
            .is_none_or(|first| first > offset)
        {
            self.first_error_offset.set(Some(offset));
        }
    }

    pub fn get_statement_at_caret(
        &self,
        db: &RoverDb,
        editor: &Editor,
        file: &RsFile,
    ) -> Option<SyntaxElement> {
        let at_caret = statement_at_caret(db, editor, file)?;
        if at_caret.kind() == RawSyntaxKind::from(SyntaxKind::WHITE_SPACE) {
            return None;
        }
        let ancestors = iter::successors(Some(at_caret), |element| {
            element.parent().map(SyntaxElement::Node)
        });
        for element in ancestors {
            let kind = element.kind();
            if kind == RawSyntaxKind::from(SyntaxKind::LBRACE)
                || kind == RawSyntaxKind::from(SyntaxKind::RBRACE)
            {
                continue;
            }

            let is_suitable_element = RsSmartEnterProcessor::is_suitable_element(&element);
            let stop_at_parent = element.parent().is_some_and(|parent| {
                let kind = parent.kind();
                RsBlock::can_cast(kind)
                    || RsFunction::can_cast(kind)
                    || RsStructItem::can_cast(kind)
            });
            if is_suitable_element || stop_at_parent {
                return Some(element);
            }
        }
        None
    }

    pub fn do_not_step_into(&self, _element: &SyntaxElement) -> bool {
        true
    }

    pub fn process_default_enter(&self, db: &RoverDb, editor: &mut Editor) {
        plain_enter(db, editor)
    }

    pub fn is_suitable_element(element: &SyntaxElement) -> bool {
        let kind = element.kind();
        RsMatchArm::can_cast(kind)
            || RsTypeAlias::can_cast(kind)
            || RsTraitAlias::can_cast(kind)
            || RsConstant::can_cast(kind)
            || RsExternCrateItem::can_cast(kind)
    }
}

struct PlainEnterProcessor;

impl FixEnterProcessor for PlainEnterProcessor {
    fn do_enter(
        &self,
        db: &RoverDb,
        _at_caret: &SyntaxElement,
        _file: &RsFile,
        editor: &mut Editor,
        _modified: bool,
    ) -> bool {
        self.plain_enter(db, editor);
        true
    }
}

/// The leaf at the caret, or the one before it when the caret is at the end of a line,
/// IntelliJ's `SmartEnterProcessor.getStatementAtCaret`.
fn statement_at_caret(db: &RoverDb, editor: &Editor, file: &RsFile) -> Option<SyntaxElement> {
    let text = editor.text();
    let caret = u32::from(editor.caret_offset()) as usize;
    let mut offset = match caret {
        0 => 0,
        _ => shift_backward(text, caret - 1).unwrap_or(0),
    };
    if text.as_bytes()[offset..caret].contains(&b'\n') {
        offset = shift_forward(text, caret);
    }
    if offset >= text.len() {
        return None;
    }
    let root = file.syntax_node(db);
    let token = root
        .syntax()
        .token_at_offset(text_offset(offset))
        .right_biased()?;
    Some(SyntaxElement::Token(token))
}

/// The largest offset up to `offset` of a character that is not a space or a tab, IntelliJ's
/// `CharArrayUtil.shiftBackward(text, offset, " \t")`.
pub(super) fn shift_backward(text: &str, offset: usize) -> Option<usize> {
    text.as_bytes()[..=offset]
        .iter()
        .rposition(|byte| !matches!(byte, b' ' | b'\t'))
}

/// The offset of the first character from `offset` on that is not a space or a tab, or the end
/// of the text, IntelliJ's `CharArrayUtil.shiftForward(text, offset, " \t")`.
pub(super) fn shift_forward(text: &str, offset: usize) -> usize {
    let rest = &text.as_bytes()[offset..];
    offset
        + rest
            .iter()
            .take_while(|byte| matches!(byte, b' ' | b'\t'))
            .count()
}

pub(super) fn text_offset(offset: usize) -> TextSize {
    TextSize::new(u32::try_from(offset).expect("invariant: documents are smaller than 4 GiB"))
}

pub(super) fn code_style_settings() -> CodeStyleSettings {
    CodeStyleSettings::new(
        CommonCodeStyleSettings::default(),
        RsCodeStyleSettings::default(),
    )
}

/// Commits the modifications of the document of `editor` to its file.
pub(super) fn commit_editor(db: &RoverDb, editor: &mut Editor) {
    if !editor.document().is_modified() {
        return;
    }
    if let Err(error) = editor.commit(db) {
        tracing::error!("cannot commit the document: {error}");
    }
}

/// Reformats `range` of the committed document of `editor`, IntelliJ's
/// `SmartEnterProcessor.reformat`.
fn reformat(db: &RoverDb, editor: &mut Editor, range: TextRange) -> Result<(), TextEditError> {
    let Some(root) = db.rust_syntax(editor.file_id()) else {
        return Ok(());
    };
    let settings = code_style_settings();
    let model = RsFormattingModelBuilder.create_model(&root, &settings);
    let edit = format_ranges(&*model, editor.text(), &[range], settings.common_settings());
    editor.apply_edit(&edit)
}

/// The element of the committed file that is the original element of `kind` after reformatting
/// moved it to `range`.
fn restore_element_at_caret(
    db: &RoverDb,
    editor: &Editor,
    kind: RawSyntaxKind,
    range: TextRange,
) -> Option<SyntaxElement> {
    let root = db.rust_syntax(editor.file_id())?;
    let covering = root.covering_element(range);
    iter::successors(Some(covering), |element| {
        element.parent().map(SyntaxElement::Node)
    })
    .find(|element| element.kind() == kind && element.text_range() == range)
}

#[cfg(test)]
mod tests {
    use rover_base::vfs::VfsPath;
    use rover_db::Change;

    use super::*;

    fn check(before: &str, after: &str) {
        let caret = "/*caret*/";
        let offset = before.find(caret).expect("caret marker");
        let text = before.replacen(caret, "", 1);
        let db = RoverDb::new();
        let path = VfsPath::new_memory("/main.rs");
        db.apply_change(
            Change::new()
                .set_file_text(path.clone(), text.as_str())
                .clone(),
        )
        .unwrap();
        let file_id = db.vfs().file_id(&path).unwrap();
        let mut editor = Editor::for_file(&db, file_id).unwrap();
        editor.move_caret_to_offset(text_offset(offset));
        let file = RsFile::from_file_id(&db, file_id).unwrap();
        RsSmartEnterProcessor::new().process(&db, &mut editor, &file);
        let mut result = editor.text().to_owned();
        result.insert_str(u32::from(editor.caret_offset()) as usize, caret);
        assert_eq!(result, after);
        assert_eq!(&*db.file_text(file_id).unwrap(), editor.text());
    }

    #[test]
    fn fix_method_call() {
        check(
            "fn f() -> i32 {\n    /*caret*/f(\n}\n",
            "fn f() -> i32 {\n    f();/*caret*/\n}\n",
        );
    }

    #[test]
    fn fix_function() {
        check("fn foo/*caret*/\n", "fn foo() {\n    /*caret*/\n}\n");
    }

    #[test]
    fn fix_nested_function() {
        check(
            "fn foo() {\n    fn bar(/*caret*/)\n}\n",
            "fn foo() {\n    fn bar() {\n        /*caret*/\n    }\n}\n",
        );
    }

    #[test]
    fn fix_struct() {
        check("struct s/*caret*/\n", "struct s {\n    /*caret*/\n}\n");
    }

    #[test]
    fn empty_line() {
        check(
            "fn main() {\n    let a = 123;\n    /*caret*/\n}\n",
            "fn main() {\n    let a = 123;\n    \n    /*caret*/\n}\n",
        );
    }

    #[test]
    fn block_expression_in_match() {
        check(
            "fn main() {\n    match a {\n        true => {}/*caret*/\n    }\n}\n",
            "fn main() {\n    match a {\n        true => {}\n        /*caret*/\n    }\n}\n",
        );
    }

    #[test]
    fn match_arm_comma() {
        check(
            "fn main() {\n    match a {\n        true => test()/*caret*/\n    }\n}\n",
            "fn main() {\n    match a {\n        true => test(),/*caret*/\n    }\n}\n",
        );
    }

    #[test]
    fn whitespace_and_semicolon() {
        check(
            "fn f(x: i32) -> i32 {\n    f(f(x))/*caret*/  ;\n}\n",
            "fn f(x: i32) -> i32 {\n    f(f(x));/*caret*/\n}\n",
        );
    }
}
