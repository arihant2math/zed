//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsProcMacroKind.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;

use crate::psi::element::PsiNode;
use crate::psi::ext::QueryAttributes;
use crate::stubs::common::RsMetaItemPsiOrStub;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsProcMacroKind {
    /// Definition:
    ///
    /// ```ignore
    /// #[proc_macro]
    /// pub fn foo(input: TokenStream) -> TokenStream {
    ///     input
    /// }
    /// ```
    ///
    /// Invocation:
    ///
    /// ```ignore
    /// foo!();
    /// ```
    FunctionLike,

    /// Definition:
    ///
    /// ```ignore
    /// #[proc_macro_derive(Foo, attributes(helper_attr))]
    /// pub fn fn_name_doesnt_matter(_item: TokenStream) -> TokenStream {
    ///     "".parse().unwrap()
    /// }
    /// ```
    ///
    /// Invocation:
    ///
    /// ```ignore
    /// #[derive(Foo)]
    /// struct Bar;
    /// ```
    Derive,

    /// Definition:
    ///
    /// ```ignore
    /// #[proc_macro_attribute]
    /// pub fn foo(_attr: TokenStream, item: TokenStream) -> TokenStream {
    ///     item
    /// }
    /// ```
    ///
    /// Invocation:
    ///
    /// ```ignore
    /// #[foo]
    /// mod bar {}
    /// ```
    Attribute,
}

impl RsProcMacroKind {
    pub fn from_def_attributes<T: RsMetaItemPsiOrStub>(
        db: &RoverDb,
        attrs: &QueryAttributes<T>,
    ) -> Option<RsProcMacroKind> {
        todo!()
    }

    /// Internal. Don't use it. It can return a non-`None` value for an item that is not a proc
    /// macro call.
    pub fn from_macro_call(
        db: &RoverDb,
        meta_item: &PsiNode<RsMetaItem>,
    ) -> Option<RsProcMacroKind> {
        todo!()
    }
}
