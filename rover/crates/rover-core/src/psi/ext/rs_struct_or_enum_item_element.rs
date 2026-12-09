//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsStructOrEnumItemElement.kt

use indexmap::IndexMap;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsEnumItem, RsImplItem, RsMetaItem, RsStructItem, RsTraitItem, RsTypeParameterList,
    RsWhereClause,
};
use rover_syntax::red::{SyntaxElement, SyntaxToken};
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    QueryAttributes, RsAttrProcMacroOwner, RsDocAndAttributeOwner, RsGenericDeclaration,
    RsItemElement, RsNameIdentifierOwner, RsNamedElement, RsOuterAttributeOwner,
    RsQualifiedNamedElement, RsTypeDeclarationElement, RsVisibility, RsVisibilityOwner, RsVisible,
};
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
        todo!()
    }

    fn derived_traits_to_meta_items(
        &self,
        db: &RoverDb,
    ) -> IndexMap<PsiNode<RsTraitItem>, PsiNode<RsMetaItem>> {
        todo!()
    }

    fn derive_meta_items(&self, db: &RoverDb) -> Vec<PsiNode<RsMetaItem>> {
        todo!()
    }

    fn first_keyword(&self, db: &RoverDb) -> Option<SyntaxElement> {
        todo!()
    }

    fn search_for_implementations(&self, db: &RoverDb) -> Vec<PsiNode<RsImplItem>> {
        todo!()
    }
}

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
        todo!()
    }

    fn custom_derive_meta_items(&self, db: &RoverDb) -> Vec<T> {
        todo!()
    }
}
