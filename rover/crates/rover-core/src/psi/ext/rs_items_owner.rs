//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsItemsOwner.kt

use std::sync::{Arc, OnceLock};

use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs};
use rover_syntax::generated::nodes::{
    RsBlock, RsMacro, RsMetaItem, RsModItem, RsReplCodeFragmentElement, RsUseItem,
};
use smol_str::SmolStr;

use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, AnyRsMod, AnyRsNamedElement, FromPsiNode, PsiElement, PsiNode,
    RsElement, RsFileNode,
};
use crate::psi::ext::rs_attr_proc_macro_owner::proc_macro_attribute_after_expansion;
use crate::psi::ext::{
    AnyRsAttrProcMacroOwner, AnyRsDocAndAttributeOwner, RsDocAndAttributeOwnerExt,
    RsExternCrateItemExt, RsFunctionExt, RsMacroCallExt, RsNamedElement, RsPossibleMacroCallExt,
};
use crate::psi::proc_macro_attribute::ProcMacroAttribute;
use crate::psi::rs_psi_manager::rust_structure_or_any_psi_modification_tracker;
use crate::types::substitution::FxIndexMap;
use crate::utils::evaluation::ThreeValuedLogic;

const EXPANDED_ITEMS_KEY: CacheNs = CacheNs::new("EXPANDED_ITEMS_KEY");

/// An element that directly contains items: a module, a block or a REPL code fragment.
pub trait RsItemsOwner: RsElement {}

any_rs_enum! {
    /// An IntelliJ-Rust `RsItemsOwner`.
    AnyRsItemsOwner {
        File(RsFileNode) = FILE,
        ModItem(RsModItem) = MOD_ITEM,
        Block(RsBlock) = BLOCK,
        ReplCodeFragment(RsReplCodeFragmentElement) = REPL_CODE_FRAGMENT_ELEMENT,
    }
}

impl RsItemsOwner for PsiNode<RsFileNode> {}

impl RsItemsOwner for PsiNode<RsModItem> {}

impl RsItemsOwner for PsiNode<RsBlock> {}

impl RsItemsOwner for PsiNode<RsReplCodeFragmentElement> {}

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
        processor: impl FnMut(&AnyRsItemElement) -> bool,
    ) -> bool {
        self.expanded_items_except_impls_and_uses(db)
            .iter()
            .any(processor)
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
        self.stub_children_of_type(db)
    }

    fn expanded_items_cached(&self, db: &RoverDb) -> Arc<RsCachedItems> {
        let key = CacheKey::new(EXPANDED_ITEMS_KEY, self.node_key());
        let deps = rust_structure_or_any_psi_modification_tracker(db, &self.psi());
        db.cached(key, deps, || {
            let mut imports = Vec::new();
            let mut macros = Vec::new();
            let mut named: FxIndexMap<SmolStr, Vec<AnyRsItemElement>> = FxIndexMap::default();
            self.process_expanded_items_internal(db, false, &mut |element| {
                match element {
                    AnyRsElement::UseItem(use_item) => imports.push(use_item.clone()),
                    AnyRsElement::Macro(macro_) => macros.push(macro_.clone()),
                    _ => {
                        let Some(item) = AnyRsItemElement::from_psi_node(element.psi()) else {
                            return false;
                        };
                        if matches!(item, AnyRsItemElement::ForeignModItem(_))
                            && is_enabled_by_cfg_self_of(db, &item)
                        {
                            for foreign_item in item.stub_children_of_type::<AnyRsItemElement>(db) {
                                if let Some(name) = item_name(db, &foreign_item) {
                                    named.entry(name).or_default().push(foreign_item);
                                }
                            }
                        } else if let Some(name) = item_name(db, &item) {
                            named.entry(name).or_default().push(item);
                        }
                    }
                }
                false
            });
            // In the case of ambiguity, remove cfg-disabled items
            for items in named.values_mut() {
                if items.len() > 1 {
                    let cfg_enabled: Vec<_> = items
                        .iter()
                        .filter(|item| is_enabled_by_cfg_self_of(db, *item))
                        .cloned()
                        .collect();
                    if !cfg_enabled.is_empty() {
                        *items = cfg_enabled;
                    }
                }
            }
            Arc::new(RsCachedItems::new(imports, macros, named))
        })
    }

    fn process_expanded_items_internal(
        &self,
        db: &RoverDb,
        with_macro_calls: bool,
        processor: &mut dyn FnMut(&AnyRsElement) -> bool,
    ) -> bool {
        self.items_and_macros(db)
            .iter()
            .any(|element| process_item(db, element, with_macro_calls, processor))
    }

    fn first_item(&self, db: &RoverDb) -> Option<AnyRsElement> {
        self.items_and_macros(db).into_iter().find(|element| {
            !matches!(
                element,
                AnyRsElement::InnerAttr(_) | AnyRsElement::OuterAttr(_) | AnyRsElement::Vis(_)
            )
        })
    }
}

/// The name an item is registered under in the namespace of its owner.
fn item_name(db: &RoverDb, item: &AnyRsItemElement) -> Option<SmolStr> {
    match item {
        AnyRsItemElement::ExternCrateItem(item) => Some(item.name_with_alias(db)),
        AnyRsItemElement::Function(function) => {
            if function.is_proc_macro_def(db) {
                function.proc_macro_name(db)
            } else {
                function.name(db)
            }
        }
        _ => AnyRsNamedElement::from_psi_node(item.psi())?.name(db),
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
    let mut derives = None;
    if let Some(owner) = element.cast::<AnyRsAttrProcMacroOwner>() {
        match proc_macro_attribute_after_expansion(db, &owner, true) {
            Some(ProcMacroAttribute::Attr { attr, .. }) => {
                if with_macro_calls && processor(&AnyRsElement::MetaItem(attr.clone())) {
                    return true;
                }
                if !is_enabled_by_cfg_self(db, element) {
                    return false;
                }
                return process_expansion(db, &attr, with_macro_calls, processor);
            }
            Some(ProcMacroAttribute::Derive { derives: it }) => derives = Some(it),
            None => {}
        }
    }

    match element {
        AnyRsElement::MacroCall(call) => {
            if with_macro_calls && processor(element) {
                return true;
            }
            if is_enabled_by_cfg_self(db, element) {
                call.process_expansion_recursively(db, &mut |expanded| {
                    process_item(db, expanded, with_macro_calls, processor)
                });
            }
        }
        AnyRsElement::Macro(_) => {
            if processor(element) {
                return true;
            }
        }
        _ if AnyRsItemElement::can_cast(element.raw_kind()) && processor(element) => {
            return true;
        }
        _ => {}
    }

    // Processing derives *after* `element` itself
    for (i, derive) in derives.iter().flatten().enumerate() {
        if i == 0 && !is_enabled_by_cfg_self(db, element) {
            return false;
        }
        if with_macro_calls && processor(&AnyRsElement::MetaItem(derive.clone())) {
            return true;
        }
        if process_expansion(db, derive, with_macro_calls, processor) {
            return true;
        }
    }

    false
}

/// Calls `process_item` for the elements `call` expands to until it returns `true`.
fn process_expansion(
    db: &RoverDb,
    call: &PsiNode<RsMetaItem>,
    with_macro_calls: bool,
    processor: &mut dyn FnMut(&AnyRsElement) -> bool,
) -> bool {
    let Some(expansion) = call.expansion(db) else {
        return false;
    };
    expansion
        .elements()
        .into_iter()
        .any(|expanded| process_item(db, &expanded.into(), with_macro_calls, processor))
}

/// Whether `element` is not an attribute owner or is not disabled by its `#[cfg()]`
/// attributes.
fn is_enabled_by_cfg_self(db: &RoverDb, element: &AnyRsElement) -> bool {
    is_enabled_by_cfg_self_of(db, element)
}

fn is_enabled_by_cfg_self_of(db: &RoverDb, element: &impl PsiElement) -> bool {
    match AnyRsDocAndAttributeOwner::from_psi_node(element.psi()) {
        Some(owner) => owner.evaluate_cfg(db, None) != ThreeValuedLogic::False,
        None => true,
    }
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
        self.cfg_enabled_named_items.get_or_init(|| {
            self.named
                .values()
                .flatten()
                .filter(|item| is_enabled_by_cfg_self_of(db, *item))
                .cloned()
                .collect()
        })
    }

    /// The cfg-enabled items named `name`, `None` if there are none.
    pub fn get_named_elements_if_cfg_enabled(
        &self,
        db: &RoverDb,
        name: &str,
    ) -> Option<Vec<AnyRsItemElement>> {
        let items: Vec<_> = self
            .named
            .get(name)?
            .iter()
            .filter(|item| is_enabled_by_cfg_self_of(db, *item))
            .cloned()
            .collect();
        (!items.is_empty()).then_some(items)
    }
}
