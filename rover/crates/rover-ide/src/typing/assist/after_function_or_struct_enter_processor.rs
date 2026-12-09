//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/assist/AfterFunctionOrStructEnterProcessor.kt

use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsStructItem};
use rover_syntax::red::SyntaxElement;

use crate::framework::editor::Editor;
use crate::typing::assist::FixEnterProcessor;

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

/// Runs the Enter action of the editor, IntelliJ's `IdeActions.ACTION_EDITOR_ENTER`.
fn enter(db: &RoverDb, editor: &mut Editor) {
    todo!()
}
