//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMetaItem.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsMetaItem, RsMetaItemArgs, RsPath, RsTraitItem};
use rover_syntax::pattern::ProcessingContext;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::AnyRsDocAndAttributeOwner;
use crate::stubs::common::{RsMetaItemArgsPsiOrStub, RsMetaItemPsiOrStub};

pub trait RsMetaItemRsMetaItemPsiOrStubExt: RsMetaItemPsiOrStub {
    /// The identifier if the path of the meta item is a single identifier.
    fn name(&self, db: &RoverDb) -> Option<SmolStr>;
}

impl<T: RsMetaItemPsiOrStub + ?Sized> RsMetaItemRsMetaItemPsiOrStubExt for T {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

/// The shape of an attribute in the templates of builtin attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AttributeTemplateType {
    /// `#[attr]`
    Word,
    /// `#[attr(...)]`
    List,
    /// `#[attr = "value"]`
    NameValueStr,
}

pub trait RsMetaItemExt {
    /// The path of the meta item, like `foo::bar`, if every segment has a name.
    fn id(&self, db: &RoverDb) -> Option<String>;

    /// The derived trait a meta item inside `#[derive(...)]` refers to. Works only for known
    /// derivable traits.
    fn resolve_to_derived_trait(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>>;

    /// The element the attribute of the meta item is attached to.
    fn owner(&self, db: &RoverDb) -> Option<AnyRsDocAndAttributeOwner>;

    /// Whether the meta item is the root of an attribute: `foo(bar)` in `#[foo(bar)]` and in
    /// `#[cfg_attr(windows, foo(bar))]` (which becomes `#[foo(bar)]` after `cfg_attr`
    /// expansion), but not `bar`. Puts the attribute into `context` under `META_ITEM_ATTR`.
    fn is_root_meta_item(&self, db: &RoverDb, context: Option<&mut ProcessingContext>) -> bool;

    fn template_type(&self, db: &RoverDb) -> AttributeTemplateType;
}

impl RsMetaItemExt for PsiNode<RsMetaItem> {
    fn id(&self, db: &RoverDb) -> Option<String> {
        todo!()
    }

    fn resolve_to_derived_trait(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        todo!()
    }

    fn owner(&self, db: &RoverDb) -> Option<AnyRsDocAndAttributeOwner> {
        todo!()
    }

    fn is_root_meta_item(&self, db: &RoverDb, context: Option<&mut ProcessingContext>) -> bool {
        todo!()
    }

    fn template_type(&self, db: &RoverDb) -> AttributeTemplateType {
        todo!()
    }
}

/// Whether `meta` is `attr` in `#[cfg_attr(condition, attr)]`.
fn is_cfg_attr_body(
    db: &RoverDb,
    meta: &PsiNode<RsMetaItem>,
    context: Option<&mut ProcessingContext>,
) -> bool {
    todo!()
}

/// Whether `meta` is the root meta item `cfg_attr(...)`.
fn is_cfg_attr_meta_item(
    db: &RoverDb,
    meta: &PsiNode<RsMetaItem>,
    context: Option<&mut ProcessingContext>,
) -> bool {
    todo!()
}

impl RsMetaItemPsiOrStub for PsiNode<RsMetaItem> {
    type Path = PsiNode<RsPath>;
    type Args = PsiNode<RsMetaItemArgs>;

    fn path(&self, db: &RoverDb) -> Option<PsiNode<RsPath>> {
        PsiNode::<RsMetaItem>::path(self, db)
    }

    fn meta_item_args(&self, db: &RoverDb) -> Option<PsiNode<RsMetaItemArgs>> {
        PsiNode::<RsMetaItem>::meta_item_args(self, db)
    }

    fn has_eq(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn value(&self, db: &RoverDb) -> Option<String> {
        todo!()
    }
}

impl RsMetaItemArgsPsiOrStub for PsiNode<RsMetaItemArgs> {
    type MetaItem = PsiNode<RsMetaItem>;

    fn meta_item_list(&self, db: &RoverDb) -> Vec<PsiNode<RsMetaItem>> {
        PsiNode::<RsMetaItemArgs>::meta_item_list(self, db)
    }
}
