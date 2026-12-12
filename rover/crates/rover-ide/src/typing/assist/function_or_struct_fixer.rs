//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/assist/FunctionOrStructFixer.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::RsFunctionExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsStructItem};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::text_edit::TextEditError;

use crate::framework::editor::Editor;
use crate::typing::assist::{Fixer, RsSmartEnterProcessor};

const APPROVED_TYPES: [SyntaxKind; 3] = [
    SyntaxKind::IDENTIFIER,
    SyntaxKind::VALUE_PARAMETER_LIST,
    SyntaxKind::RET_TYPE,
];

pub struct FunctionOrStructFixer;

impl Fixer<RsSmartEnterProcessor> for FunctionOrStructFixer {
    fn apply(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        _processor: &RsSmartEnterProcessor,
        element: &SyntaxElement,
    ) -> Result<(), TextEditError> {
        let kind = element.kind();
        if !APPROVED_TYPES
            .iter()
            .any(|&approved| RawSyntaxKind::from(approved) == kind)
        {
            return Ok(());
        }
        let Some(parent) = element.parent() else {
            return Ok(());
        };

        let prefix = if let Some(function) = RsFunction::cast(parent.clone()) {
            let function = PsiNode::new(function);
            if function.block(db).is_some() {
                None
            } else if function.value_parameter_list(db).is_none() {
                Some("()")
            } else if !function.raw_return_type(db).is_unknown() {
                Some("")
            } else {
                None
            }
        } else if is_struct_or_union_and_identifier(&parent) {
            Some("")
        } else {
            None
        };
        let Some(prefix) = prefix else {
            return Ok(());
        };

        editor.insert_string(parent.text_range().end(), &format!("{prefix} {{ }}"))
    }
}

fn is_struct_or_union_and_identifier(element: &SyntaxNode) -> bool {
    RsStructItem::cast(element.clone())
        .is_some_and(|item| item.tuple_fields().is_none() && item.block_fields().is_none())
}
