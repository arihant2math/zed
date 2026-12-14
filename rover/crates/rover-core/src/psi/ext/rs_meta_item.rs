//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMetaItem.kt

use std::iter;

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind::{LPAREN, UNSAFE, WHITE_SPACE};
use rover_syntax::generated::nodes::{RsMetaItem, RsMetaItemArgs, RsPath, RsTraitItem};
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::red::{SyntaxNode, SyntaxToken};
use rover_syntax::token_type::RS_COMMENTS;
use smol_str::SmolStr;

use crate::lang_core::rs_psi_pattern::RsPsiPattern;
use crate::psi::builtin_attributes::prelude_builtin_attribute_macro;
use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::{
    AnyRsAttr, AnyRsDocAndAttributeOwner, PsiElementPsiNodeExt, RsAttrExt, RsLitExprExt,
    RsReferenceElement, RsReferenceElementBase,
};
use crate::stubs::common::{RsMetaItemArgsPsiOrStub, RsMetaItemPsiOrStub, RsPathPsiOrStub};

pub trait RsMetaItemRsMetaItemPsiOrStubExt: RsMetaItemPsiOrStub {
    /// The identifier if the path of the meta item is a single identifier.
    fn name(&self, db: &RoverDb) -> Option<SmolStr>;

    /// [`RsMetaItemRsMetaItemPsiOrStubExt::name`], or the name of the built-in attribute macro
    /// if the path goes through a standard prelude (`::core::prelude::v1::derive`).
    fn attribute_name(&self, db: &RoverDb) -> Option<SmolStr>;
}

impl<T: RsMetaItemPsiOrStub> RsMetaItemRsMetaItemPsiOrStubExt for T {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        let path = RsMetaItemPsiOrStub::path(self, db)?;
        if path.has_colon_colon(db) {
            return None;
        }
        path.reference_name(db)
    }

    fn attribute_name(&self, db: &RoverDb) -> Option<SmolStr> {
        let path = RsMetaItemPsiOrStub::path(self, db)?;
        if !path.has_colon_colon(db) {
            return path.reference_name(db);
        }
        let mut segments = Vec::new();
        let mut segment = Some(path);
        while let Some(path) = segment {
            if segments.len() == 4 {
                return None;
            }
            segments.push(path.reference_name(db)?);
            segment = path.path(db);
        }
        segments.reverse();
        prelude_builtin_attribute_macro(&segments).map(SmolStr::new_static)
    }
}

/// The `unsafe` keyword of the `unsafe(...)` wrapper around the meta item `meta_item`, as in
/// `#[unsafe(no_mangle)]` or `#[cfg_attr(unix, unsafe(no_mangle))]`.
pub fn unsafe_wrapper_keyword(meta_item: &SyntaxNode) -> Option<SyntaxToken> {
    let mut preceding = iter::successors(meta_item.prev_sibling_or_token(), |it| {
        it.prev_sibling_or_token()
    })
    .filter(|it| it.kind() != WHITE_SPACE.raw() && !RS_COMMENTS.contains(it.kind()));
    if preceding.next()?.kind() != LPAREN.raw() {
        return None;
    }
    preceding
        .next()?
        .into_token()
        .filter(|keyword| keyword.kind() == UNSAFE.raw())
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
        let mut names = Vec::new();
        let mut path = PsiNode::<RsMetaItem>::path(self, db);
        while let Some(segment) = path {
            names.push(RsReferenceElementBase::reference_name(&segment, db)?);
            path = segment.path(db);
        }
        if names.is_empty() {
            return None;
        }
        names.reverse();
        Some(names.join("::"))
    }

    fn resolve_to_derived_trait(&self, db: &RoverDb) -> Option<PsiNode<RsTraitItem>> {
        let reference = PsiNode::<RsMetaItem>::path(self, db)?.reference(db)?;
        let mut traits = reference
            .multi_resolve(db)
            .into_iter()
            .filter_map(|element| element.cast::<PsiNode<RsTraitItem>>());
        let single = traits.next()?;
        traits.next().is_none().then_some(single)
    }

    fn owner(&self, db: &RoverDb) -> Option<AnyRsDocAndAttributeOwner> {
        self.ancestor_strict::<AnyRsAttr>(db)?.owner(db)
    }

    fn is_root_meta_item(&self, db: &RoverDb, context: Option<&mut ProcessingContext>) -> bool {
        if let Some(parent) = self.parent(db)
            && AnyRsAttr::can_cast(parent.raw_kind())
        {
            if let Some(context) = context {
                context.put(&RsPsiPattern::META_ITEM_ATTR, parent.syntax(db));
            }
            return true;
        }

        is_cfg_attr_body(db, self, context)
    }

    fn template_type(&self, db: &RoverDb) -> AttributeTemplateType {
        if PsiNode::<RsMetaItem>::meta_item_args(self, db).is_some() {
            AttributeTemplateType::List
        } else if RsMetaItemPsiOrStub::has_eq(self, db) {
            AttributeTemplateType::NameValueStr
        } else {
            AttributeTemplateType::Word
        }
    }
}

/// Whether `meta` is `attr` in `#[cfg_attr(condition, attr)]`.
fn is_cfg_attr_body(
    db: &RoverDb,
    meta: &PsiNode<RsMetaItem>,
    context: Option<&mut ProcessingContext>,
) -> bool {
    let Some(args) = meta
        .parent(db)
        .and_then(|parent| parent.cast::<RsMetaItemArgs>())
    else {
        return false;
    };
    let Some(parent_meta) = args
        .parent(db)
        .and_then(|parent| parent.cast::<RsMetaItem>())
    else {
        return false;
    };

    if !is_cfg_attr_meta_item(db, &parent_meta, context) {
        return false;
    }

    let condition_part = args.meta_item_list(db).into_iter().next();
    condition_part.is_none_or(|condition| condition != *meta)
}

/// Whether `meta` is the root meta item `cfg_attr(...)`.
fn is_cfg_attr_meta_item(
    db: &RoverDb,
    meta: &PsiNode<RsMetaItem>,
    context: Option<&mut ProcessingContext>,
) -> bool {
    meta.name(db).is_some_and(|name| name == "cfg_attr") && meta.is_root_meta_item(db, context)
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
        match self.green_stub(db) {
            Some(stub) => stub.has_eq,
            None => self.syntax_node(db).eq().is_some(),
        }
    }

    fn value(&self, db: &RoverDb) -> Option<String> {
        self.lit_expr(db)?.string_value(db)
    }

    fn is_unsafe(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_unsafe,
            None => unsafe_wrapper_keyword(&self.syntax(db)).is_some(),
        }
    }
}

impl RsMetaItemArgsPsiOrStub for PsiNode<RsMetaItemArgs> {
    type MetaItem = PsiNode<RsMetaItem>;

    fn meta_item_list(&self, db: &RoverDb) -> Vec<PsiNode<RsMetaItem>> {
        PsiNode::<RsMetaItemArgs>::meta_item_list(self, db)
    }
}
