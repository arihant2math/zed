//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsItemsOwner.kt

use std::sync::{Arc, OnceLock};

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsMacro, RsModItem, RsUseItem};
use smol_str::SmolStr;

use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, PsiNode, RsElement, RsFileNode,
};
use crate::types::substitution::FxIndexMap;

/// An element that directly contains items: a module or a block.
pub trait RsItemsOwner: RsElement {}

any_rs_enum! {
    /// An IntelliJ-Rust `RsItemsOwner`.
    AnyRsItemsOwner {
        File(RsFileNode) = FILE,
        ModItem(RsModItem) = MOD_ITEM,
        Block(RsBlock) = BLOCK,
    }
}

impl RsItemsOwner for PsiNode<RsFileNode> {}

impl RsItemsOwner for PsiNode<RsModItem> {}

impl RsItemsOwner for PsiNode<RsBlock> {}

impl RsItemsOwner for AnyRsMod {}

impl RsItemsOwner for AnyRsItemsOwner {}

impl From<AnyRsMod> for AnyRsItemsOwner {
    fn from(mod_: AnyRsMod) -> AnyRsItemsOwner {
        match mod_ {
            AnyRsMod::File(file) => AnyRsItemsOwner::File(file),
            AnyRsMod::ModItem(mod_item) => AnyRsItemsOwner::ModItem(mod_item),
        }
    }
}

pub trait RsItemsOwnerExt: RsItemsOwner {
    /// The direct child items, macros and macro calls, taken from stubs when available.
    fn items_and_macros(&self, db: &RoverDb) -> Vec<AnyRsElement>;

    /// Calls `processor` for the cfg-enabled named items, including those produced by macros,
    /// except impls and uses, until it returns `true`.
    fn process_expanded_items_except_impls_and_uses(
        &self,
        db: &RoverDb,
        mut processor: impl FnMut(&AnyRsItemElement) -> bool,
    ) -> bool {
        self.expanded_items_except_impls_and_uses(db)
            .iter()
            .any(|item| processor(item))
    }

    fn expanded_items_except_impls_and_uses(&self, db: &RoverDb) -> Vec<AnyRsItemElement> {
        self.expanded_items_cached(db)
            .cfg_enabled_named_items(db)
            .to_vec()
    }

    /// The items of the owner, including those produced by macros, grouped for name
    /// resolution. Cached until the Rust structure or the local modification tracker of an
    /// enclosing function changes.
    fn expanded_items_cached(&self, db: &RoverDb) -> Arc<RsCachedItems>;

    /// Calls `processor` for the items, including those produced by macros (and the macro
    /// calls themselves if `with_macro_calls`), until it returns `true`.
    fn process_expanded_items_internal(
        &self,
        db: &RoverDb,
        with_macro_calls: bool,
        processor: &mut dyn FnMut(&AnyRsElement) -> bool,
    ) -> bool;

    /// The first child that is not an attribute, a visibility or a doc comment.
    fn first_item(&self, db: &RoverDb) -> Option<AnyRsElement>;
}

impl<T: RsItemsOwner + ?Sized> RsItemsOwnerExt for T {
    fn items_and_macros(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        todo!()
    }

    fn expanded_items_cached(&self, db: &RoverDb) -> Arc<RsCachedItems> {
        todo!()
    }

    fn process_expanded_items_internal(
        &self,
        db: &RoverDb,
        with_macro_calls: bool,
        processor: &mut dyn FnMut(&AnyRsElement) -> bool,
    ) -> bool {
        todo!()
    }

    fn first_item(&self, db: &RoverDb) -> Option<AnyRsElement> {
        todo!()
    }
}

/// Calls `processor` for `element` if it is an item, a macro or (if `with_macro_calls`) a
/// macro call, and for the items its macro calls, attribute macros and derives expand to.
fn process_item(
    db: &RoverDb,
    element: &AnyRsElement,
    with_macro_calls: bool,
    processor: &mut dyn FnMut(&AnyRsElement) -> bool,
) -> bool {
    todo!()
}

/// Whether `element` is not an attribute owner or is not disabled by its `#[cfg()]`
/// attributes.
fn is_enabled_by_cfg_self(db: &RoverDb, element: &AnyRsElement) -> bool {
    todo!()
}

/// The items of an items owner grouped for the hot path of name resolution,
/// `processItemDeclarations`.
#[derive(Debug)]
pub struct RsCachedItems {
    pub imports: Vec<PsiNode<RsUseItem>>,
    /// May contain cfg-disabled items. `macro` 2.0 definitions are in `named`.
    pub legacy_macros: Vec<PsiNode<RsMacro>>,
    /// May contain cfg-disabled items.
    pub named: FxIndexMap<SmolStr, Vec<AnyRsItemElement>>,
    cfg_enabled_named_items: OnceLock<Vec<AnyRsItemElement>>,
}

impl RsCachedItems {
    pub fn new(
        imports: Vec<PsiNode<RsUseItem>>,
        legacy_macros: Vec<PsiNode<RsMacro>>,
        named: FxIndexMap<SmolStr, Vec<AnyRsItemElement>>,
    ) -> RsCachedItems {
        RsCachedItems {
            imports,
            legacy_macros,
            named,
            cfg_enabled_named_items: OnceLock::new(),
        }
    }

    /// The named items that are not disabled by `#[cfg()]` attributes.
    pub fn cfg_enabled_named_items(&self, db: &RoverDb) -> &[AnyRsItemElement] {
        self.cfg_enabled_named_items.get_or_init(|| todo!())
    }

    /// The cfg-enabled items named `name`, `None` if there are none.
    pub fn get_named_elements_if_cfg_enabled(
        &self,
        db: &RoverDb,
        name: &str,
    ) -> Option<Vec<AnyRsItemElement>> {
        todo!()
    }
}
