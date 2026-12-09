//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsFieldsOwner.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBlockFields, RsEnumVariant, RsNamedFieldDecl, RsStructItem, RsTupleFieldDecl, RsTupleFields,
};
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsMod, PsiNode};
use crate::psi::ext::{
    AnyRsFieldDecl, RsNameIdentifierOwner, RsNamedElement, RsQualifiedNamedElement,
};
use crate::types::ty::Ty;

/// A struct or an enum variant.
pub trait RsFieldsOwner: RsNameIdentifierOwner + RsQualifiedNamedElement {
    fn block_fields(&self, db: &RoverDb) -> Option<PsiNode<RsBlockFields>>;

    fn tuple_fields(&self, db: &RoverDb) -> Option<PsiNode<RsTupleFields>>;
}

any_rs_enum! {
    $ dispatch_fields_owner;
    /// An IntelliJ-Rust `RsFieldsOwner`.
    AnyRsFieldsOwner {
        StructItem(RsStructItem) = STRUCT_ITEM,
        EnumVariant(RsEnumVariant) = ENUM_VARIANT,
    }
}

impl RsFieldsOwner for PsiNode<RsStructItem> {
    fn block_fields(&self, db: &RoverDb) -> Option<PsiNode<RsBlockFields>> {
        PsiNode::<RsStructItem>::block_fields(self, db)
    }

    fn tuple_fields(&self, db: &RoverDb) -> Option<PsiNode<RsTupleFields>> {
        PsiNode::<RsStructItem>::tuple_fields(self, db)
    }
}

impl RsFieldsOwner for PsiNode<RsEnumVariant> {
    fn block_fields(&self, db: &RoverDb) -> Option<PsiNode<RsBlockFields>> {
        PsiNode::<RsEnumVariant>::block_fields(self, db)
    }

    fn tuple_fields(&self, db: &RoverDb) -> Option<PsiNode<RsTupleFields>> {
        PsiNode::<RsEnumVariant>::tuple_fields(self, db)
    }
}

impl RsNamedElement for AnyRsFieldsOwner {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        dispatch_fields_owner!(self, |it| it.name(db))
    }

    fn set_name(&self, db: &RoverDb, editor: &mut SyntaxEditor, name: &str) {
        dispatch_fields_owner!(self, |it| it.set_name(db, editor, name))
    }
}

impl RsNameIdentifierOwner for AnyRsFieldsOwner {
    fn name_identifier(&self, db: &RoverDb) -> Option<SyntaxToken> {
        dispatch_fields_owner!(self, |it| it.name_identifier(db))
    }
}

impl RsQualifiedNamedElement for AnyRsFieldsOwner {
    fn crate_relative_path(&self, db: &RoverDb) -> Option<String> {
        dispatch_fields_owner!(self, |it| it.crate_relative_path(db))
    }
}

impl RsFieldsOwner for AnyRsFieldsOwner {
    fn block_fields(&self, db: &RoverDb) -> Option<PsiNode<RsBlockFields>> {
        dispatch_fields_owner!(self, |it| RsFieldsOwner::block_fields(it, db))
    }

    fn tuple_fields(&self, db: &RoverDb) -> Option<PsiNode<RsTupleFields>> {
        dispatch_fields_owner!(self, |it| RsFieldsOwner::tuple_fields(it, db))
    }
}

pub trait RsFieldsOwnerExt: RsFieldsOwner {
    /// The named fields followed by the positional fields, without cfg-disabled ones.
    fn fields(&self, db: &RoverDb) -> Vec<AnyRsFieldDecl> {
        self.named_fields(db)
            .into_iter()
            .map(AnyRsFieldDecl::from)
            .chain(
                self.positional_fields(db)
                    .into_iter()
                    .map(AnyRsFieldDecl::from),
            )
            .collect()
    }

    /// The named fields that are not disabled by `#[cfg()]` attributes.
    fn named_fields(&self, db: &RoverDb) -> Vec<PsiNode<RsNamedFieldDecl>>;

    /// The tuple fields that are not disabled by `#[cfg()]` attributes.
    fn positional_fields(&self, db: &RoverDb) -> Vec<PsiNode<RsTupleFieldDecl>>;

    /// Whether every field is visible from `mod_`: a struct with a private field cannot be
    /// instantiated outside of the field's visibility.
    fn can_be_instantiated_in(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool;

    fn field_types(&self, db: &RoverDb) -> Vec<Ty>;

    /// `true` for `struct S;` and `enum E { A }`, `false` for `struct S {}` and `struct S();`.
    fn is_fieldless(&self, db: &RoverDb) -> bool {
        self.block_fields(db).is_none() && self.tuple_fields(db).is_none()
    }

    fn size(&self, db: &RoverDb) -> usize {
        self.fields(db).len()
    }
}

impl<T: RsFieldsOwner + ?Sized> RsFieldsOwnerExt for T {
    fn named_fields(&self, db: &RoverDb) -> Vec<PsiNode<RsNamedFieldDecl>> {
        todo!()
    }

    fn positional_fields(&self, db: &RoverDb) -> Vec<PsiNode<RsTupleFieldDecl>> {
        todo!()
    }

    fn can_be_instantiated_in(&self, db: &RoverDb, mod_: &AnyRsMod) -> bool {
        todo!()
    }

    fn field_types(&self, db: &RoverDb) -> Vec<Ty> {
        todo!()
    }
}
