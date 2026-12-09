//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/errors/MacroExpansionAndParsingError.kt

use rover_syntax::parser::MacroExpansionContext;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MacroExpansionAndParsingError<E> {
    ExpansionError(E),
    ParsingError {
        expansion_text: String,
        context: MacroExpansionContext,
    },
    MacroCallSyntaxError,
}
