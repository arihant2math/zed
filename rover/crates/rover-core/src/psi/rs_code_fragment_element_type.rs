//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsCodeFragmentElementType.kt

use rover_syntax::generated::SyntaxKind;
use rover_syntax::parser::{
    parse_expression_code_fragment, parse_repl_code_fragment, parse_statement_code_fragment,
    parse_type_path_code_fragment, parse_type_reference_code_fragment,
    parse_value_path_code_fragment,
};
use rover_syntax::red::{SyntaxNode, TreeOrigin};

/// The element type of the root of a code fragment: parses the text of the fragment as an
/// `element_type` node.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RsCodeFragmentElementType {
    element_type: SyntaxKind,
    debug_name: &'static str,
}

impl RsCodeFragmentElementType {
    pub const EXPR: RsCodeFragmentElementType = RsCodeFragmentElementType::new(
        SyntaxKind::EXPRESSION_CODE_FRAGMENT_ELEMENT,
        "RS_EXPR_CODE_FRAGMENT",
    );
    pub const STMT: RsCodeFragmentElementType = RsCodeFragmentElementType::new(
        SyntaxKind::STATEMENT_CODE_FRAGMENT_ELEMENT,
        "RS_STMT_CODE_FRAGMENT",
    );
    pub const TYPE_REF: RsCodeFragmentElementType = RsCodeFragmentElementType::new(
        SyntaxKind::TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT,
        "RS_TYPE_REF_CODE_FRAGMENT",
    );
    pub const TYPE_PATH: RsCodeFragmentElementType = RsCodeFragmentElementType::new(
        SyntaxKind::TYPE_PATH_CODE_FRAGMENT_ELEMENT,
        "RS_TYPE_PATH_CODE_FRAGMENT",
    );
    pub const VALUE_PATH: RsCodeFragmentElementType = RsCodeFragmentElementType::new(
        SyntaxKind::VALUE_PATH_CODE_FRAGMENT_ELEMENT,
        "RS_VALUE_PATH_CODE_FRAGMENT",
    );
    pub const REPL: RsCodeFragmentElementType = RsCodeFragmentElementType::new(
        SyntaxKind::REPL_CODE_FRAGMENT_ELEMENT,
        "RS_REPL_CODE_FRAGMENT",
    );

    pub const fn new(
        element_type: SyntaxKind,
        debug_name: &'static str,
    ) -> RsCodeFragmentElementType {
        RsCodeFragmentElementType {
            element_type,
            debug_name,
        }
    }

    pub fn element_type(&self) -> SyntaxKind {
        self.element_type
    }

    pub fn debug_name(&self) -> &'static str {
        self.debug_name
    }

    /// Parses `text` into a tree with the given origin whose root is the code fragment element.
    pub fn parse_contents(&self, text: &str, origin: TreeOrigin) -> Option<SyntaxNode> {
        let root = match self.element_type {
            SyntaxKind::EXPRESSION_CODE_FRAGMENT_ELEMENT => {
                parse_expression_code_fragment(text, origin).syntax_node()
            }
            SyntaxKind::STATEMENT_CODE_FRAGMENT_ELEMENT => {
                parse_statement_code_fragment(text, origin).syntax_node()
            }
            SyntaxKind::TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT => {
                parse_type_reference_code_fragment(text, origin).syntax_node()
            }
            SyntaxKind::TYPE_PATH_CODE_FRAGMENT_ELEMENT => {
                parse_type_path_code_fragment(text, origin).syntax_node()
            }
            SyntaxKind::VALUE_PATH_CODE_FRAGMENT_ELEMENT => {
                parse_value_path_code_fragment(text, origin).syntax_node()
            }
            SyntaxKind::REPL_CODE_FRAGMENT_ELEMENT => {
                parse_repl_code_fragment(text, origin).syntax_node()
            }
            _ => return None,
        };
        Some(root)
    }
}
