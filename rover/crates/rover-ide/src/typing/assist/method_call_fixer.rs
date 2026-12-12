//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/assist/MethodCallFixer.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsCallExpr;
use rover_syntax::red::SyntaxElement;
use rover_syntax::text_edit::TextEditError;

use crate::framework::editor::Editor;
use crate::typing::assist::{Fixer, RsSmartEnterProcessor};

pub struct MethodCallFixer;

impl Fixer<RsSmartEnterProcessor> for MethodCallFixer {
    fn apply(
        &self,
        _db: &RoverDb,
        editor: &mut Editor,
        _processor: &RsSmartEnterProcessor,
        element: &SyntaxElement,
    ) -> Result<(), TextEditError> {
        let Some(call) = element
            .as_node()
            .and_then(|node| RsCallExpr::cast(node.clone()))
        else {
            return Ok(());
        };
        let Some(arg_list) = call.value_argument_list() else {
            return Ok(());
        };
        let last_child = arg_list.syntax().last_child_or_token();
        if last_child.is_some_and(|last| last.text() != ")") {
            editor.insert_string(call.syntax().text_range().end(), ")")?;
        }
        Ok(())
    }
}
