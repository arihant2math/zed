//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsItemElement.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstant, RsEnumItem, RsExternCrateItem, RsForeignModItem, RsFunction, RsImplItem, RsMacro2,
    RsModDeclItem, RsModItem, RsStructItem, RsTraitAlias, RsTraitItem, RsTypeAlias, RsUseItem,
};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::SyntaxToken;
use rustc_hash::FxHashSet;

pub use crate::psi::element::AnyRsItemElement;
use crate::psi::element::{PsiNode, RsElement};
use crate::psi::ext::{
    RsConstantExt, RsConstantKind, RsDocAndAttributeOwner, RsOuterAttributeOwner, RsStructItemExt,
    RsStructKind, RsVisibilityOwner,
};
use crate::resolve::name_resolution::process_nested_scopes_upwards;
use crate::resolve::namespace::TYPES;
use crate::resolve::processors::create_stoppable_processor;
use crate::resolve::scope_entry::ScopeEntry;

/// An item: an element of `RS_ITEMS`.
pub trait RsItemElement: RsVisibilityOwner + RsOuterAttributeOwner {}

macro_rules! item_elements {
    ($($node:ty),+ $(,)?) => {
        $(impl RsItemElement for PsiNode<$node> {})+
    };
}

item_elements!(
    RsConstant,
    RsEnumItem,
    RsExternCrateItem,
    RsForeignModItem,
    RsFunction,
    RsImplItem,
    RsMacro2,
    RsModDeclItem,
    RsModItem,
    RsStructItem,
    RsTraitAlias,
    RsTraitItem,
    RsTypeAlias,
    RsUseItem,
);

impl RsDocAndAttributeOwner for AnyRsItemElement {}

impl RsOuterAttributeOwner for AnyRsItemElement {}

impl RsItemElement for AnyRsItemElement {}

pub trait RsItemElementExt: RsItemElement {
    /// The kind of the item as it is called in diagnostics, like `function` or `trait alias`.
    fn item_kind_name(&self, db: &RoverDb) -> &'static str;

    /// The indefinite article for [`RsItemElementExt::item_kind_name`].
    fn article(&self) -> &'static str;

    /// The keyword that starts the definition of the item, like `fn` or `struct`.
    fn item_def_keyword(&self, db: &RoverDb) -> Option<SyntaxToken>;
}

impl<T: RsItemElement + ?Sized> RsItemElementExt for T {
    fn item_kind_name(&self, db: &RoverDb) -> &'static str {
        let psi = self.psi();
        let Some(kind) = SyntaxKind::from_raw(psi.raw_kind()) else {
            return "item";
        };
        match kind {
            SyntaxKind::MOD_ITEM | SyntaxKind::MOD_DECL_ITEM => "module",
            SyntaxKind::FUNCTION => "function",
            SyntaxKind::CONSTANT => match psi.cast::<RsConstant>() {
                Some(constant) => match constant.constant_kind(db) {
                    RsConstantKind::Static | RsConstantKind::MutStatic => "static",
                    RsConstantKind::Const => "constant",
                },
                None => "item",
            },
            SyntaxKind::STRUCT_ITEM => match psi.cast::<RsStructItem>() {
                Some(item) => match item.struct_kind(db) {
                    RsStructKind::Struct => "struct",
                    RsStructKind::Union => "union",
                },
                None => "item",
            },
            SyntaxKind::ENUM_ITEM => "enum",
            SyntaxKind::TRAIT_ITEM => "trait",
            SyntaxKind::TRAIT_ALIAS => "trait alias",
            SyntaxKind::TYPE_ALIAS => "type alias",
            SyntaxKind::IMPL_ITEM => "impl",
            SyntaxKind::USE_ITEM => "use item",
            SyntaxKind::FOREIGN_MOD_ITEM => "foreign module",
            SyntaxKind::EXTERN_CRATE_ITEM => "extern crate",
            SyntaxKind::MACRO_2 => "macro",
            _ => "item",
        }
    }

    fn article(&self) -> &'static str {
        if self.kind() == rover_syntax::generated::SyntaxKind::IMPL_ITEM {
            "an"
        } else {
            "a"
        }
    }

    fn item_def_keyword(&self, db: &RoverDb) -> Option<SyntaxToken> {
        let psi = self.psi();
        match SyntaxKind::from_raw(psi.raw_kind())? {
            SyntaxKind::MOD_ITEM => psi.cast::<RsModItem>()?.syntax_node(db).mod_(),
            SyntaxKind::MOD_DECL_ITEM => psi.cast::<RsModDeclItem>()?.syntax_node(db).mod_(),
            SyntaxKind::FUNCTION => psi.cast::<RsFunction>()?.syntax_node(db).fn_(),
            SyntaxKind::CONSTANT => {
                let constant = psi.cast::<RsConstant>()?.syntax_node(db);
                constant.const_().or_else(|| constant.static_())
            }
            SyntaxKind::STRUCT_ITEM => {
                let item = psi.cast::<RsStructItem>()?;
                item.syntax_node(db).struct_().or_else(|| item.union(db))
            }
            SyntaxKind::ENUM_ITEM => psi.cast::<RsEnumItem>()?.syntax_node(db).enum_(),
            SyntaxKind::TRAIT_ITEM => psi.cast::<RsTraitItem>()?.syntax_node(db).trait_(),
            SyntaxKind::TRAIT_ALIAS => psi.cast::<RsTraitAlias>()?.syntax_node(db).trait_(),
            SyntaxKind::TYPE_ALIAS => psi.cast::<RsTypeAlias>()?.syntax_node(db).type_kw(),
            SyntaxKind::IMPL_ITEM => psi.cast::<RsImplItem>()?.syntax_node(db).impl_(),
            SyntaxKind::USE_ITEM => psi.cast::<RsUseItem>()?.syntax_node(db).use_(),
            SyntaxKind::FOREIGN_MOD_ITEM => psi
                .cast::<RsForeignModItem>()?
                .syntax_node(db)
                .extern_abi()?
                .extern_(),
            SyntaxKind::EXTERN_CRATE_ITEM => {
                psi.cast::<RsExternCrateItem>()?.syntax_node(db).extern_()
            }
            SyntaxKind::MACRO_2 => psi.cast::<RsMacro2>()?.syntax_node(db).macro_kw(),
            _ => None,
        }
    }
}

/// The items that are visible from `scope` in the types namespace.
pub fn filter_in_scope<T: RsItemElement + Clone>(
    db: &RoverDb,
    items: impl IntoIterator<Item = T>,
    scope: &impl RsElement,
) -> Vec<T> {
    let items: Vec<T> = items.into_iter().collect();
    let mut remaining: FxHashSet<NodeKey> = items.iter().map(|item| item.node_key()).collect();
    let mut processor = create_stoppable_processor(|entry| {
        remaining.remove(&entry.element().node_key());
        remaining.is_empty()
    });
    process_nested_scopes_upwards(db, scope, TYPES, &mut processor);
    drop(processor);
    if remaining.is_empty() {
        return items;
    }
    items
        .into_iter()
        .filter(|item| !remaining.contains(&item.node_key()))
        .collect()
}
