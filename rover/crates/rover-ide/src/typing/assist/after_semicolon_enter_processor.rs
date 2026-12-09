//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/assist/AfterSemicolonEnterProcessor.kt

use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExprStmt, RsLetDecl};
use rover_syntax::red::SyntaxElement;

use crate::framework::editor::Editor;
use crate::typing::assist::{FixEnterProcessor, RsSmartEnterProcessor};

pub struct AfterSemicolonEnterProcessor;

impl FixEnterProcessor for AfterSemicolonEnterProcessor {
    fn do_enter(
        &self,
        _db: &RoverDb,
        at_caret: &SyntaxElement,
        _file: &RsFile,
        editor: &mut Editor,
        modified: bool,
    ) -> bool {
        if !modified {
            return false;
        }

        let kind = at_caret.kind();
        let is_suitable_element = RsSmartEnterProcessor::is_suitable_element(at_caret)
            || RsExprStmt::can_cast(kind)
            || RsLetDecl::can_cast(kind);
        if !is_suitable_element {
            return false;
        }

        editor.move_caret_to_offset(at_caret.text_range().end());
        true
    }
}
