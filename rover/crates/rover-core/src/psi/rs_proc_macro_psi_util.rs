//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/RsProcMacroPsiUtil.kt

use std::iter;

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsMetaItem, RsMetaItemArgs};
use rover_syntax::red::{SyntaxElement, SyntaxNode};

use crate::macros::proc::ProcMacroApplicationService;
use crate::psi::builtin_attributes::{RS_BUILTIN_ATTRIBUTES, RS_BUILTIN_TOOL_ATTRIBUTES};
use crate::psi::custom_attributes::CustomAttributes;
use crate::psi::element::{FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    AnyRsAttr, AnyRsAttrProcMacroOwner, RsAttrExt, RsAttrProcMacroOwner, RsDocAndAttributeOwnerExt,
    RsElementExt, RsMetaItemRsMetaItemPsiOrStubExt,
};
use crate::psi::proc_macro_attribute::is_builtin_attribute_shadowed_by_macro_use;
use crate::resolve::KNOWN_DERIVABLE_TRAITS;
use crate::stubs::common::RsPathPsiOrStub;
use crate::stubs::common::{RsAttrProcMacroOwnerPsiOrStub, RsMetaItemPsiOrStub};
use crate::stubs::stub_implementations::RsStubPayload;
use crate::stubs::stub_interfaces::{
    has_shadowed_std_derive, is_shadowable_builtin_attribute, traversed_raw_attributes,
};

pub struct RsProcMacroPsiUtil;

impl RsProcMacroPsiUtil {
    pub fn can_be_in_proc_macro_call_body(db: &RoverDb, psi_element: &SyntaxElement) -> bool {
        if !ProcMacroApplicationService::is_any_enabled() {
            return false;
        }
        let start = match psi_element {
            SyntaxElement::Node(node) => Some(node.clone()),
            SyntaxElement::Token(token) => token.parent(),
        };
        iter::successors(start, SyntaxNode::parent)
            .any(|node| RsProcMacroPsiUtil::may_be_proc_macro_call(db, node))
    }

    /// Whether `node` is an item that may be the call of an attribute or derive procedural
    /// macro, ignoring whether procedural macros are enabled.
    pub fn may_be_proc_macro_call(db: &RoverDb, node: SyntaxNode) -> bool {
        AnyRsAttrProcMacroOwner::from_psi_node(PsiNode::new(RsNode::from(node)))
            .is_some_and(|item| RsProcMacroPsiUtil::can_have_proc_macro_call(db, &item))
    }

    fn can_have_proc_macro_call(db: &RoverDb, item: &impl RsAttrProcMacroOwner) -> bool {
        let check_derives = matches!(
            PsiElement::kind(item),
            SyntaxKind::STRUCT_ITEM | SyntaxKind::ENUM_ITEM
        );
        for meta in item.get_traversed_raw_attributes(db, false).meta_items {
            if RsProcMacroPsiUtil::can_be_proc_macro_attribute_call(
                db,
                &meta,
                &CustomAttributes::empty(),
            ) && ProcMacroApplicationService::is_attr_enabled()
            {
                return true;
            }
            if check_derives
                && meta.attribute_name(db).as_deref() == Some("derive")
                && meta
                    .meta_item_args_list(db)
                    .iter()
                    .any(|derive| RsProcMacroPsiUtil::can_be_custom_derive(db, derive))
            {
                return ProcMacroApplicationService::is_derive_enabled();
            }
        }
        false
    }

    /// Returns true if `meta_item` can be a custom (non-std) derive macro call:
    ///
    /// ```ignore
    /// #[derive(Clone, Foo)]
    ///               //^ custom derive
    /// ```
    ///
    /// The function is syntax-based, i.e. it doesn't perform name resolution or index lookup.
    ///
    /// A derive named like a std one (e.g. `Clone`) is custom if it may be shadowed by an
    /// imported derive macro of the same name.
    pub fn can_be_custom_derive(db: &RoverDb, meta_item: &PsiNode<RsMetaItem>) -> bool {
        is_derived_trait_meta_item(db, meta_item)
            && (RsProcMacroPsiUtil::can_be_custom_derive_without_context_check(db, meta_item)
                || RsProcMacroPsiUtil::may_have_shadowed_std_derive(db, meta_item))
    }

    /// Whether the item owning the derive `meta_item` derives a std trait whose name is also
    /// imported as a derive macro, see the `MAY_HAVE_SHADOWED_STD_DERIVE` stub flag.
    pub fn may_have_shadowed_std_derive(db: &RoverDb, meta_item: &PsiNode<RsMetaItem>) -> bool {
        if meta_item
            .name(db)
            .is_none_or(|name| !KNOWN_DERIVABLE_TRAITS.contains_key(name.as_str()))
        {
            return false;
        }
        let Some(owner) = meta_item
            .parent(db)
            .and_then(|parent| parent.parent(db))
            .and_then(|derive| derive.cast::<RsMetaItem>())
            .and_then(|derive| root_meta_item_attr(db, &derive))
            .and_then(|attr| attr.owner(db))
            .and_then(|owner| owner.cast::<AnyRsAttrProcMacroOwner>())
        else {
            return false;
        };
        let stub = owner.attribute_stub(db);
        match stub
            .as_ref()
            .and_then(|stub| stub.payload::<RsStubPayload>())
            .and_then(RsStubPayload::as_attribute_owner)
        {
            Some(stub) => stub.may_have_shadowed_std_derive(),
            None => RsProcMacroPsiUtil::may_have_shadowed_std_derive_in_syntax(&owner.syntax(db)),
        }
    }

    /// The `MAY_HAVE_SHADOWED_STD_DERIVE` stub flag computed from the syntax of `owner`.
    pub fn may_have_shadowed_std_derive_in_syntax(owner: &SyntaxNode) -> bool {
        has_shadowed_std_derive(owner, &traversed_raw_attributes(owner, true))
    }

    pub fn can_be_custom_derive_without_context_check(
        db: &RoverDb,
        meta_item: &impl RsMetaItemPsiOrStub,
    ) -> bool {
        meta_item
            .name(db)
            .and_then(|name| KNOWN_DERIVABLE_TRAITS.get(name.as_str()).copied())
            .is_none_or(|known| !known.is_std())
    }

    pub fn can_be_proc_macro_attribute_call(
        db: &RoverDb,
        meta_item: &PsiNode<RsMetaItem>,
        custom_attrs: &CustomAttributes,
    ) -> bool {
        let Some(containing_attr) = root_meta_item_attr(db, meta_item) else {
            return false;
        };
        if containing_attr.kind() != SyntaxKind::OUTER_ATTR {
            return false;
        }
        let Some(owner) = containing_attr
            .owner(db)
            .filter(|owner| AnyRsAttrProcMacroOwner::can_cast(owner.raw_kind()))
        else {
            return false;
        };

        RsProcMacroPsiUtil::can_be_proc_macro_attribute_call_without_context_check(
            db,
            meta_item,
            custom_attrs,
        ) || meta_item.name(db).is_some_and(|name| {
            is_shadowable_builtin_attribute(&name) && {
                let crate_ = owner.containing_crate(db);
                !crate_.is_fake() && is_builtin_attribute_shadowed_by_macro_use(db, &*crate_, &name)
            }
        })
    }

    pub fn can_be_proc_macro_attribute_call_without_context_check(
        db: &RoverDb,
        meta_item: &impl RsMetaItemPsiOrStub,
        custom_attrs: &CustomAttributes,
    ) -> bool {
        match meta_item.attribute_name(db) {
            // A possible multi-segment path `#[foo::bar]`
            None => {
                let Some(mut base) = meta_item.path(db) else {
                    return false;
                };
                while let Some(qualifier) = base.path(db) {
                    base = qualifier;
                }
                let Some(base) = base.reference_name(db) else {
                    return false;
                };
                !RS_BUILTIN_TOOL_ATTRIBUTES.contains(&base.as_str())
                    && !custom_attrs.custom_tools.contains(&base)
            }
            Some(name) => {
                !RS_BUILTIN_ATTRIBUTES.contains_key(&name)
                    && !custom_attrs.custom_attrs.contains(&name)
            }
        }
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
        matches!(
            PsiElement::kind(item),
            SyntaxKind::IMPL_ITEM
                | SyntaxKind::FUNCTION
                | SyntaxKind::CONSTANT
                | SyntaxKind::EXTERN_CRATE_ITEM
                | SyntaxKind::STRUCT_ITEM
                | SyntaxKind::TRAIT_ITEM
                | SyntaxKind::TRAIT_ALIAS
                | SyntaxKind::TYPE_ALIAS
        )
    }

    /// Whether `item` is a struct or an enum.
    ///
    /// [`RsAttrProcMacroOwnerPsiOrStub`] does not expose the kind of the owner, so every owner
    /// is accepted. Owners of `#[derive]` attributes other than structs and enums are invalid
    /// code, and the callers only ask about owners that have such attributes.
    pub fn can_own_derive_attrs<T: RsMetaItemPsiOrStub>(
        _item: &impl RsAttrProcMacroOwnerPsiOrStub<T>,
    ) -> bool {
        true
    }
}

/// `RsPsiPattern.derivedTraitMetaItem`, following stub parents like IntelliJ's PSI patterns do,
/// so that the syntax tree of a stub-based meta item is not loaded.
pub(crate) fn is_derived_trait_meta_item(db: &RoverDb, meta_item: &PsiNode<RsMetaItem>) -> bool {
    let Some(derive) = meta_item
        .parent(db)
        .and_then(|parent| parent.parent(db))
        .and_then(|grand_parent| grand_parent.cast::<RsMetaItem>())
    else {
        return false;
    };
    derive
        .attribute_name(db)
        .is_some_and(|name| name == "derive" || name == "derive_const")
        && root_meta_item_attr(db, &derive)
            .and_then(|attr| attr.owner(db))
            .is_some_and(|owner| {
                matches!(
                    owner.kind(),
                    SyntaxKind::STRUCT_ITEM | SyntaxKind::ENUM_ITEM
                )
            })
}

/// The attribute of `meta_item` if it is a root meta item (`RsMetaItem.isRootMetaItem`), i.e.
/// the meta item of an attribute or the attribute in `#[cfg_attr(condition, attr)]`.
fn root_meta_item_attr(db: &RoverDb, meta_item: &PsiNode<RsMetaItem>) -> Option<AnyRsAttr> {
    let parent = meta_item.parent(db)?;
    if let Some(attr) = AnyRsAttr::from_psi_node(parent.clone()) {
        return Some(attr);
    }
    let args = parent.cast::<RsMetaItemArgs>()?;
    let parent_meta_item = args.parent(db)?.cast::<RsMetaItem>()?;
    if parent_meta_item.name(db)? != "cfg_attr" {
        return None;
    }
    let attr = root_meta_item_attr(db, &parent_meta_item)?;
    let condition_part = args.meta_item_list(db).into_iter().next();
    condition_part
        .is_none_or(|condition| condition != *meta_item)
        .then_some(attr)
}
