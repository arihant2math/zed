//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsProcMacroKind.kt

use std::sync::LazyLock;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::pattern::PsiPattern;

use crate::lang_core::rs_psi_pattern::RsPsiPattern;
use crate::psi::element::PsiNode;
use crate::psi::ext::{QueryAttributes, RsMetaItemExt, RsMetaItemRsMetaItemPsiOrStubExt};
use crate::stubs::common::RsMetaItemPsiOrStub;

static DERIVED_TRAIT_META_ITEM: LazyLock<PsiPattern> =
    LazyLock::new(RsPsiPattern::derived_trait_meta_item);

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
        attrs
            .meta_items
            .iter()
            .find_map(|meta| match meta.name(db).as_deref() {
                Some("proc_macro") => Some(RsProcMacroKind::FunctionLike),
                Some("proc_macro_attribute") => Some(RsProcMacroKind::Attribute),
                Some("proc_macro_derive") => Some(RsProcMacroKind::Derive),
                _ => None,
            })
    }

    /// Internal. Don't use it. It can return a non-`None` value for an item that is not a proc
    /// macro call.
    pub fn from_macro_call(
        db: &RoverDb,
        meta_item: &PsiNode<RsMetaItem>,
    ) -> Option<RsProcMacroKind> {
        if DERIVED_TRAIT_META_ITEM.accepts(&meta_item.syntax(db).into()) {
            Some(RsProcMacroKind::Derive)
        } else if meta_item.is_root_meta_item(db, None) {
            Some(RsProcMacroKind::Attribute)
        } else {
            None
        }
    }
}
