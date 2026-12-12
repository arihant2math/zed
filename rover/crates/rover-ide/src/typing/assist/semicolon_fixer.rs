//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/assist/SemicolonFixer.kt

use rover_core::psi::element::AnyRsMod;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlock, RsMembers};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;
use rover_syntax::text_edit::TextEditError;

use crate::framework::editor::Editor;
use crate::typing::assist::{Fixer, RsSmartEnterProcessor};

pub struct SemicolonFixer;

impl Fixer<RsSmartEnterProcessor> for SemicolonFixer {
    fn apply(
        &self,
        _db: &RoverDb,
        editor: &mut Editor,
        _processor: &RsSmartEnterProcessor,
        element: &SyntaxElement,
    ) -> Result<(), TextEditError> {
        let Some(parent) = element.parent() else {
            return Ok(());
        };
        let kind = parent.kind();
        if !RsBlock::can_cast(kind) && !AnyRsMod::can_cast(kind) && !RsMembers::can_cast(kind) {
            return Ok(());
        }
        let semicolon = RawSyntaxKind::from(SyntaxKind::SEMICOLON);
        let has_semicolon = element.as_node().is_some_and(|node| {
            node.children_with_tokens()
                .any(|child| child.kind() == semicolon)
        });
        if has_semicolon {
            return Ok(());
        }
        editor.insert_string(element.text_range().end(), ";")
    }
}
