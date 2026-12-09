//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsProcMacroPsiUtil.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMetaItem;
use rover_syntax::red::SyntaxElement;

use crate::psi::custom_attributes::CustomAttributes;
use crate::psi::element::PsiNode;
use crate::psi::ext::RsAttrProcMacroOwner;
use crate::stubs::common::{RsAttrProcMacroOwnerPsiOrStub, RsMetaItemPsiOrStub};
use crate::stubs::stub_implementations::RsStubPayload;

pub struct RsProcMacroPsiUtil;

impl RsProcMacroPsiUtil {
    pub fn can_be_in_proc_macro_call_body(db: &RoverDb, psi_element: &SyntaxElement) -> bool {
        todo!()
    }

    fn can_have_proc_macro_call(db: &RoverDb, item: &impl RsAttrProcMacroOwner) -> bool {
        todo!()
    }

    /// Returns true if `meta_item` can be a custom (non-std) derive macro call:
    ///
    /// ```ignore
    /// #[derive(Clone, Foo)]
    ///               //^ custom derive
    /// ```
    ///
    /// The function is syntax-based, i.e. it doesn't perform name resolution or index lookup.
    pub fn can_be_custom_derive(db: &RoverDb, meta_item: &PsiNode<RsMetaItem>) -> bool {
        todo!()
    }

    pub fn can_be_custom_derive_without_context_check(
        db: &RoverDb,
        meta_item: &impl RsMetaItemPsiOrStub,
    ) -> bool {
        todo!()
    }

    pub fn can_be_proc_macro_attribute_call(
        db: &RoverDb,
        meta_item: &PsiNode<RsMetaItem>,
        custom_attrs: &CustomAttributes,
    ) -> bool {
        todo!()
    }

    pub fn can_be_proc_macro_attribute_call_without_context_check(
        db: &RoverDb,
        meta_item: &impl RsMetaItemPsiOrStub,
        custom_attrs: &CustomAttributes,
    ) -> bool {
        todo!()
    }

    /// Returns true if `meta_item` can be an attribute proc macro call or a custom (non-std)
    /// derive macro call:
    ///
    /// ```ignore
    /// #[foobar]
    /// //^ attribute proc macro call
    /// struct A;
    ///
    /// #[derive(Clone, Foo)]
    ///               //^ custom derive
    /// struct B;
    /// ```
    ///
    /// The function is syntax-based, i.e. it doesn't perform name resolution or index lookup.
    pub fn can_be_proc_macro_call(db: &RoverDb, meta_item: &PsiNode<RsMetaItem>) -> bool {
        RsProcMacroPsiUtil::can_be_custom_derive(db, meta_item)
            || RsProcMacroPsiUtil::can_be_proc_macro_attribute_call(
                db,
                meta_item,
                &CustomAttributes::empty(),
            )
    }

    /// Sometimes we want to ignore a proc macro attribute, i.e. leave the item as is. Due to low
    /// level name resolution engine limitations, we can't do such "fallback" for all kinds of
    /// items.
    pub fn can_fall_back_attr_macro_to_original_item_rs_attr_proc_macro_owner_stub(
        item: &RsStubPayload,
    ) -> bool {
        matches!(item, RsStubPayload::ImplItem(_))
            || item.as_named().is_some()
                && !matches!(
                    item,
                    RsStubPayload::EnumItem(_)
                        | RsStubPayload::ModItem(_)
                        | RsStubPayload::Macro(_)
                        | RsStubPayload::Macro2(_)
                )
    }

    /// See [`RsProcMacroPsiUtil::can_fall_back_attr_macro_to_original_item_rs_attr_proc_macro_owner_stub`].
    pub fn can_fall_back_attr_macro_to_original_item_rs_attr_proc_macro_owner(
        item: &impl RsAttrProcMacroOwner,
    ) -> bool {
        todo!()
    }

    pub fn can_own_derive_attrs<T: RsMetaItemPsiOrStub>(
        item: &impl RsAttrProcMacroOwnerPsiOrStub<T>,
    ) -> bool {
        todo!()
    }
}
