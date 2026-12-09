//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/MacroCallBody.kt

use crate::macros::range_map::MappedText;
use crate::psi::rs_proc_macro_kind::RsProcMacroKind;

/// The input of a macro expansion.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MacroCallBody {
    /// The body of a function-like macro call: the text between the braces of `foo!(...)`.
    FunctionLike { text: String },
    /// The item a custom derive is applied to.
    Derive { item: MappedText },
    /// An attribute procedural macro body consists of two parts: an `item` part and an `attr`
    /// part.
    ///
    /// ```rust,ignore
    /// #[foo(bar)]
    /// fn baz() {}
    /// ```
    ///
    /// In this example, `bar` is the `attr` part and `fn baz() {}` is the `item` part.
    ///
    /// An attribute procedural macro declaration accepts `attr` and `item` as parameters:
    ///
    /// ```rust,ignore
    /// #[proc_macro_attribute]
    /// pub fn foo(attr: TokenStream, item: TokenStream) -> TokenStream {
    ///     attr
    /// }
    /// ```
    Attribute {
        item: MappedText,
        attr: MappedText,
        fixup_rust_syntax_errors: bool,
    },
}

impl MacroCallBody {
    pub fn kind(&self) -> RsProcMacroKind {
        match self {
            MacroCallBody::Attribute { .. } => RsProcMacroKind::Attribute,
            MacroCallBody::Derive { .. } => RsProcMacroKind::Derive,
            MacroCallBody::FunctionLike { .. } => RsProcMacroKind::FunctionLike,
        }
    }
}
