//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/assist/CommaFixer.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsMatchArm};
use rover_syntax::red::SyntaxElement;
use rover_syntax::text_edit::TextEditError;

use crate::framework::editor::Editor;
use crate::typing::assist::{Fixer, RsSmartEnterProcessor};

pub struct CommaFixer;

impl Fixer<RsSmartEnterProcessor> for CommaFixer {
    fn apply(
        &self,
        _db: &RoverDb,
        editor: &mut Editor,
        _processor: &RsSmartEnterProcessor,
        element: &SyntaxElement,
    ) -> Result<(), TextEditError> {
        let Some(arm) = element
            .as_node()
            .and_then(|node| RsMatchArm::cast(node.clone()))
        else {
            return Ok(());
        };
        if !matches!(arm.expr(), Some(RsExpr::BlockExpr(_))) && arm.comma().is_none() {
            editor.insert_string(arm.syntax().text_range().end(), ",")?;
        }
        Ok(())
    }
}
