//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/CfgUtils.kt

use rover_db::RoverDb;

use crate::crate_::CrateRef;
use crate::psi::element::PsiElement;
use crate::psi::ext::RsAttr;

pub trait CfgUtilsExt: PsiElement {
    /// Whether no `#[cfg()]` attribute of the element or of its ancestors disables it.
    fn is_enabled_by_cfg(&self, db: &RoverDb) -> bool {
        is_enabled_by_cfg_inner(db, self, None)
    }

    /// Whether the element [is enabled by cfg](CfgUtilsExt::is_enabled_by_cfg) and is not
    /// inside an element under an attribute procedural macro. It is `true` for the attribute
    /// macro itself:
    ///
    /// ```text
    /// #[a_macro]  // `true` for the attribute
    /// fn foo() {} // `false` for the function
    /// ```
    fn exists_after_expansion(&self, db: &RoverDb) -> bool {
        self.exists_after_expansion_with_crate(db, None)
    }

    fn exists_after_expansion_with_crate(&self, db: &RoverDb, crate_: Option<&CrateRef>) -> bool {
        matches!(
            self.get_code_status(db, crate_),
            RsCodeStatus::Code | RsCodeStatus::CfgUnknown
        )
    }

    fn is_enabled_by_cfg_with_crate(&self, db: &RoverDb, crate_: &CrateRef) -> bool {
        is_enabled_by_cfg_inner(db, self, Some(crate_))
    }

    /// Whether the `#[cfg()]` attributes of an ancestor evaluate to unknown.
    fn is_cfg_unknown(&self, db: &RoverDb) -> bool;

    /// The status of the code of the element. Prefer
    /// [`exists_after_expansion`](CfgUtilsExt::exists_after_expansion) or
    /// [`is_enabled_by_cfg`](CfgUtilsExt::is_enabled_by_cfg).
    fn get_code_status(&self, db: &RoverDb, crate_: Option<&CrateRef>) -> RsCodeStatus;

    /// Whether the element is under `#[cfg(test)]` or in a `#[test]` function.
    fn is_under_cfg_test(&self, db: &RoverDb) -> bool;
}

impl<T: PsiElement + ?Sized> CfgUtilsExt for T {
    fn is_cfg_unknown(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn get_code_status(&self, db: &RoverDb, crate_: Option<&CrateRef>) -> RsCodeStatus {
        todo!()
    }

    fn is_under_cfg_test(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

fn is_enabled_by_cfg_inner<T: CfgUtilsExt + ?Sized>(
    db: &RoverDb,
    element: &T,
    crate_: Option<&CrateRef>,
) -> bool {
    matches!(
        element.get_code_status(db, crate_),
        RsCodeStatus::Code | RsCodeStatus::AttrProcMacroCall | RsCodeStatus::CfgUnknown
    )
}

/// The status of a piece of code with respect to `#[cfg()]` attributes and attribute procedural
/// macros, see [`CfgUtilsExt::get_code_status`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsCodeStatus {
    /// ```text
    /// #[cfg(feature = "foo")]
    /// fn foo() {}
    /// ```
    CfgDisabled,
    /// ```text
    /// #[cfg(some_unknown_cfg)]
    /// fn foo() {}
    /// ```
    ///
    /// See `Crate::evaluate_unknown_cfg_to_false`.
    CfgUnknown,
    /// ```text
    /// use my_proc_macro_crate::my_proc_macro;
    ///
    /// #[my_proc_macro]
    /// fn foo() {}
    /// ```
    AttrProcMacroCall,
    /// Regular Rust code.
    Code,
}

pub trait CfgUtilsRsAttrExt: RsAttr {
    /// Whether the attribute is a `#[cfg_attr()]` whose condition is false.
    fn is_disabled_cfg_attr_attribute(&self, db: &RoverDb, crate_: &CrateRef) -> bool;
}

impl<T: RsAttr + ?Sized> CfgUtilsRsAttrExt for T {
    fn is_disabled_cfg_attr_attribute(&self, db: &RoverDb, crate_: &CrateRef) -> bool {
        todo!()
    }
}
