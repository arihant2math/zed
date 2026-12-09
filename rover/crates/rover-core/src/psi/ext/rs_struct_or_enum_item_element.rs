//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsStructOrEnumItemElement.kt

use indexmap::IndexMap;
use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsEnumItem, RsImplItem, RsMetaItem, RsStructItem, RsTraitItem, RsTypeParameterList,
    RsTypeReference, RsWhereClause,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::token_set::TokenSet;
use smol_str::SmolStr;

use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::{
    QueryAttributes, RsAttrProcMacroOwner, RsDocAndAttributeOwner, RsDocAndAttributeOwnerExt,
    RsElementExt, RsGenericDeclaration, RsItemElement, RsMetaItemExt, RsNameIdentifierOwner,
    RsNamedElement, RsOuterAttributeOwner, RsQualifiedNamedElement, RsTypeDeclarationElement,
    RsVisibility, RsVisibilityOwner, RsVisible,
};
use crate::psi::rs_proc_macro_psi_util::RsProcMacroPsiUtil;
use crate::stubs::common::RsMetaItemPsiOrStub;
pub use crate::types::ty::AnyRsStructOrEnumItemElement;
use crate::types::ty::Ty;

/// A struct, a union or an enum.
pub trait RsStructOrEnumItemElement:
    RsQualifiedNamedElement
    + RsItemElement
    + RsAttrProcMacroOwner
    + RsGenericDeclaration
    + RsTypeDeclarationElement
    + RsNameIdentifierOwner
{
}

impl RsStructOrEnumItemElement for PsiNode<RsStructItem> {}

impl RsStructOrEnumItemElement for PsiNode<RsEnumItem> {}

macro_rules! dispatch_struct_or_enum {
    ($value:expr, |$it:ident| $body:expr) => {
        match $value {
            AnyRsStructOrEnumItemElement::StructItem($it) => $body,
            AnyRsStructOrEnumItemElement::EnumItem($it) => $body,
        }
    };
}

impl RsNamedElement for AnyRsStructOrEnumItemElement {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        dispatch_struct_or_enum!(self, |it| it.name(db))
    }

    fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        dispatch_struct_or_enum!(self, |it| it.set_name(db, editor, name))
    }
}

impl RsNameIdentifierOwner for AnyRsStructOrEnumItemElement {
    fn name_identifier(&self, db: &RoverDb) -> Option<SyntaxToken> {
        dispatch_struct_or_enum!(self, |it| it.name_identifier(db))
    }
}

impl RsQualifiedNamedElement for AnyRsStructOrEnumItemElement {
    fn crate_relative_path(&self, db: &RoverDb) -> Option<String> {
        dispatch_struct_or_enum!(self, |it| it.crate_relative_path(db))
    }
}

impl RsVisible for AnyRsStructOrEnumItemElement {
    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        dispatch_struct_or_enum!(self, |it| it.visibility(db))
    }

    fn is_public(&self, db: &RoverDb) -> bool {
        dispatch_struct_or_enum!(self, |it| it.is_public(db))
    }
}

impl RsVisibilityOwner for AnyRsStructOrEnumItemElement {}

impl RsDocAndAttributeOwner for AnyRsStructOrEnumItemElement {}

impl RsOuterAttributeOwner for AnyRsStructOrEnumItemElement {}

impl RsItemElement for AnyRsStructOrEnumItemElement {}

impl RsAttrProcMacroOwner for AnyRsStructOrEnumItemElement {}

impl RsGenericDeclaration for AnyRsStructOrEnumItemElement {
    fn type_parameter_list(&self, db: &RoverDb) -> Option<PsiNode<RsTypeParameterList>> {
        dispatch_struct_or_enum!(self, |it| it.type_parameter_list(db))
    }

    fn where_clause(&self, db: &RoverDb) -> Option<PsiNode<RsWhereClause>> {
        dispatch_struct_or_enum!(self, |it| it.where_clause(db))
    }
}

impl RsTypeDeclarationElement for AnyRsStructOrEnumItemElement {
    fn declared_type(&self, db: &RoverDb) -> Ty {
        dispatch_struct_or_enum!(self, |it| it.declared_type(db))
    }
}

impl RsStructOrEnumItemElement for AnyRsStructOrEnumItemElement {}

pub trait RsStructOrEnumItemElementExt: RsStructOrEnumItemElement {
    /// The traits named in `#[derive(...)]` attributes that resolve.
    fn derived_traits(&self, db: &RoverDb) -> Vec<PsiNode<RsTraitItem>>;

    fn derived_traits_to_meta_items(
        &self,
        db: &RoverDb,
    ) -> IndexMap<PsiNode<RsTraitItem>, PsiNode<RsMetaItem>>;

    /// The meta items inside `#[derive(...)]` attributes.
    fn derive_meta_items(&self, db: &RoverDb) -> Vec<PsiNode<RsMetaItem>>;

    /// The visibility modifier or, if there is none, the `struct`, `union` or `enum` keyword.
    fn first_keyword(&self, db: &RoverDb) -> Option<SyntaxElement>;

    /// The impls of the struct or enum.
    fn search_for_implementations(&self, db: &RoverDb) -> Vec<PsiNode<RsImplItem>>;
}

impl<T: RsStructOrEnumItemElement + ?Sized> RsStructOrEnumItemElementExt for T {
    fn derived_traits(&self, db: &RoverDb) -> Vec<PsiNode<RsTraitItem>> {
        self.derive_meta_items(db)
            .into_iter()
            .filter_map(|meta| meta.resolve_to_derived_trait(db))
            .collect()
    }

    fn derived_traits_to_meta_items(
        &self,
        db: &RoverDb,
    ) -> IndexMap<PsiNode<RsTraitItem>, PsiNode<RsMetaItem>> {
        self.derive_meta_items(db)
            .into_iter()
            .filter_map(|meta| Some((meta.resolve_to_derived_trait(db)?, meta)))
            .collect()
    }

    fn derive_meta_items(&self, db: &RoverDb) -> Vec<PsiNode<RsMetaItem>> {
        self.query_attributes(db).derive_meta_items(db)
    }

    fn first_keyword(&self, db: &RoverDb) -> Option<SyntaxElement> {
        let psi = self.psi();
        if let Some(struct_item) = psi.cast::<RsStructItem>() {
            return match struct_item.vis(db) {
                Some(vis) => Some(vis.syntax(db).into()),
                None => support::token_in(&struct_item.syntax(db), STRUCT_OR_UNION).map(Into::into),
            };
        }
        let enum_item = psi.cast::<RsEnumItem>()?;
        match enum_item.vis(db) {
            Some(vis) => Some(vis.syntax(db).into()),
            None => enum_item.syntax_node(db).enum_().map(Into::into),
        }
    }

    fn search_for_implementations(&self, db: &RoverDb) -> Vec<PsiNode<RsImplItem>> {
        self.search_references(db, None)
            .into_iter()
            .filter_map(|reference| {
                let mut topmost = reference
                    .element()
                    .ancestor_strict::<PsiNode<RsTypeReference>>(db)?;
                while let Some(next) = topmost.ancestor_strict::<PsiNode<RsTypeReference>>(db) {
                    topmost = next;
                }
                topmost.parent(db)?.cast::<RsImplItem>()
            })
            .collect()
    }
}

const STRUCT_OR_UNION: TokenSet =
    TokenSet::new(&[SyntaxKind::STRUCT.raw(), SyntaxKind::UNION.raw()]);

pub trait RsStructOrEnumItemElementQueryAttributesExt<T> {
    /// The meta items inside `#[derive(...)]` attributes.
    fn derive_meta_items(&self, db: &RoverDb) -> Vec<T>;

    /// The derive meta items that can be custom derive procedural macros.
    fn custom_derive_meta_items(&self, db: &RoverDb) -> Vec<T>;
}

impl<T: RsMetaItemPsiOrStub + Clone> RsStructOrEnumItemElementQueryAttributesExt<T>
    for QueryAttributes<T>
{
    fn derive_meta_items(&self, db: &RoverDb) -> Vec<T> {
        self.derive_attributes(db)
            .iter()
            .flat_map(|attr| attr.meta_item_args_list(db))
            .collect()
    }

    fn custom_derive_meta_items(&self, db: &RoverDb) -> Vec<T> {
        RsStructOrEnumItemElementQueryAttributesExt::derive_meta_items(self, db)
            .into_iter()
            .filter(|meta| RsProcMacroPsiUtil::can_be_custom_derive_without_context_check(db, meta))
            .collect()
    }
}
