//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ProcMacroAttribute.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;

use crate::crate_::Crate;
use crate::psi::custom_attributes::CustomAttributes;
use crate::psi::element::PsiNode;
use crate::psi::ext::RsAttrProcMacroOwner;
use crate::psi::hardcoded_proc_macro_properties::KnownProcMacroKind;
use crate::stubs::common::{RsAttrProcMacroOwnerPsiOrStub, RsMetaItemPsiOrStub};
use crate::stubs::stub_interfaces::RsAttributeOwnerStub;

/// Tells whether some item (an `RsAttrProcMacroOwner`) is a procedural macro call or not.
/// Use `RsAttrProcMacroOwner::proc_macro_attribute` to get its value for some item.
///
/// # Examples
///
/// This function is an attribute procedural macro call (i.e. it is [`ProcMacroAttribute::Attr`]).
///
/// ```ignore
/// #[foobar]
/// fn main() {}
/// ```
///
/// This function is not an attribute procedural macro because `no_mangle` is a built-in
/// attribute (see `RS_BUILTIN_ATTRIBUTES`).
///
/// ```ignore
/// #[no_mangle]
/// fn foo() {}
/// ```
///
/// This function is not an attribute procedural macro because `rustfmt` is a built-in tool (see
/// `RS_BUILTIN_TOOL_ATTRIBUTES`).
///
/// ```ignore
/// #[rustfmt::skip]
/// fn main() {}
/// ```
///
/// This struct is not an attribute procedural macro, but it has a custom derive macro call (i.e.
/// it is [`ProcMacroAttribute::Derive`]) because a procedural macro attribute cannot be after a
/// derive attribute.
///
/// ```ignore
/// #[derive(Foobar)]
/// #[baz]
/// struct S;
/// ```
///
/// This function is not considered a macro because the `tokio::main` macro is hardcoded to be
/// treated as a built-in attribute (see `RS_HARDCODED_PROC_MACRO_ATTRIBUTES`).
///
/// ```ignore
/// #[tokio::main]
/// fn main() {}
/// ```
///
/// This struct is considered an attribute procedural macro call (i.e. it is
/// [`ProcMacroAttribute::Attr`]), but `rustc` treats this struct as just a struct with a custom
/// derive `serde::Deserialize` and a helper attribute `serde(deny_unknown_fields)`. We
/// intentionally don't support such `rustc` behavior because it is too hard to implement, and it
/// is going to be deprecated (see <https://github.com/rust-lang/rust/issues/79202>).
///
/// ```ignore
/// #[serde(deny_unknown_fields)]
/// #[derive(serde::Deserialize)]
/// struct S;
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ProcMacroAttribute<T> {
    /// The item has no attribute procedural macros, but may have custom derive attributes.
    Derive { derives: Vec<T> },
    /// The item has an attribute procedural macro call, `attr`.
    Attr {
        attr: T,
        /// The index of `attr` (starting from 0) in the `query_attributes` of the attribute
        /// owner.
        index: usize,
    },
}

impl<T> ProcMacroAttribute<T> {
    pub fn attr(&self) -> Option<&T> {
        match self {
            ProcMacroAttribute::Derive { .. } => None,
            ProcMacroAttribute::Attr { attr, .. } => Some(attr),
        }
    }
}

impl<T: RsMetaItemPsiOrStub> ProcMacroAttribute<T> {
    /// Internal utility.
    ///
    /// Differs from [`ProcMacroAttribute::get_proc_macro_attribute`] in that it does not take
    /// into account hardcoded macro attributes (`RS_HARDCODED_PROC_MACRO_ATTRIBUTES`).
    ///
    /// `stub` is the attribute stub of `owner`: its `attribute_stub` if `owner` is a PSI element,
    /// or `owner` itself if it is a stub.
    pub fn get_proc_macro_attribute_without_resolve(
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwnerPsiOrStub<T>,
        stub: Option<&dyn RsAttributeOwnerStub>,
        explicit_crate: Option<&dyn Crate>,
        with_derives: bool,
        explicit_custom_attributes: Option<&CustomAttributes>,
        ignore_proc_macros_disabled: bool,
    ) -> Vec<ProcMacroAttribute<T>> {
        todo!()
    }

    pub fn get_all_possible_proc_macro_attributes(
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwnerPsiOrStub<T>,
        stub: Option<&dyn RsAttributeOwnerStub>,
        crate_: &dyn Crate,
    ) -> Vec<ProcMacroAttribute<T>> {
        Self::get_proc_macro_attribute_without_resolve(
            db,
            owner,
            stub,
            Some(crate_),
            true,
            None,
            false,
        )
    }
}

impl ProcMacroAttribute<PsiNode<RsMetaItem>> {
    /// In most cases you should use `RsAttrProcMacroOwner::proc_macro_attribute` instead.
    ///
    /// Differs from [`ProcMacroAttribute::get_proc_macro_attribute_without_resolve`] in that it
    /// takes into account hardcoded macro attributes (`RS_HARDCODED_PROC_MACRO_ATTRIBUTES`).
    ///
    /// `stub` is the `attribute_stub` of `owner`.
    pub fn get_proc_macro_attribute(
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwner,
        stub: Option<&dyn RsAttributeOwnerStub>,
        explicit_crate: Option<&dyn Crate>,
        with_derives: bool,
        ignore_proc_macros_disabled: bool,
    ) -> Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> {
        Self::get_proc_macro_attribute_with_hardcoded(
            db,
            owner,
            stub,
            explicit_crate,
            with_derives,
            ignore_proc_macros_disabled,
            None,
        )
    }

    /// Returns the proc macro attributes from the `RS_HARDCODED_PROC_MACRO_ATTRIBUTES` list
    /// applied to `owner`, if any.
    pub fn get_hardcoded_proc_macro_attributes(
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwner,
    ) -> Vec<KnownProcMacroKind> {
        todo!()
    }

    fn get_proc_macro_attribute_with_hardcoded(
        db: &RoverDb,
        owner: &impl RsAttrProcMacroOwner,
        stub: Option<&dyn RsAttributeOwnerStub>,
        explicit_crate: Option<&dyn Crate>,
        with_derives: bool,
        ignore_proc_macros_disabled: bool,
        out_ignored_attributes: Option<&mut Vec<KnownProcMacroKind>>,
    ) -> Option<ProcMacroAttribute<PsiNode<RsMetaItem>>> {
        todo!()
    }
}
