//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/LazyElements.kt

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::parser::rust_parser_util::has_proper_token_tree_brace_balance;
use rover_syntax::red::SyntaxNode;

/// The lazily parsed element type named `name`.
pub fn factory(name: &str) -> Option<&'static dyn RsReparseableElementType> {
    match name {
        "MACRO_ARGUMENT" => Some(&RsMacroArgumentElementType),
        "MACRO_BODY" => Some(&RsMacroBodyElementType),
        _ => {
            tracing::error!("Unknown element {name}");
            None
        }
    }
}

/// A lazily parsed element type whose nodes can be reparsed in place when their text is edited,
/// IntelliJ's `IReparseableElementType`.
pub trait RsReparseableElementType: Send + Sync {
    fn kind(&self) -> SyntaxKind;

    /// Whether `buffer` can be parsed as the content of a node of this type whose parent is
    /// `parent`.
    fn is_parsable(&self, _db: &RoverDb, _parent: Option<&SyntaxNode>, _buffer: &str) -> bool {
        false
    }

    /// Whether `current_node` can be reparsed in place after its text is changed to `new_text`.
    fn is_reparseable(&self, db: &RoverDb, current_node: &SyntaxNode, new_text: &str) -> bool {
        self.is_parsable(db, current_node.parent().as_ref(), new_text)
    }
}

pub struct RsMacroArgumentElementType;

impl RsReparseableElementType for RsMacroArgumentElementType {
    fn kind(&self) -> SyntaxKind {
        SyntaxKind::MACRO_ARGUMENT
    }

    /// Special macros are not reparseable because a change in the content of a macro argument
    /// can change the type of the argument (e.g. to `VEC_MACRO_ARGUMENT`).
    fn is_parsable(&self, db: &RoverDb, parent: Option<&SyntaxNode>, buffer: &str) -> bool {
        todo!()
    }
}

pub struct RsMacroBodyElementType;

impl RsReparseableElementType for RsMacroBodyElementType {
    fn kind(&self) -> SyntaxKind {
        SyntaxKind::MACRO_BODY
    }

    fn is_reparseable(&self, _db: &RoverDb, _current_node: &SyntaxNode, new_text: &str) -> bool {
        has_proper_token_tree_brace_balance(new_text)
    }
}
