//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsFieldDecl.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsNamedFieldDecl, RsTupleFieldDecl, RsTypeReference};

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    AnyRsFieldsOwner, PsiElementExt, RsDocAndAttributeOwner, RsNamedElementExt,
    RsOuterAttributeOwner, RsTupleFieldDeclExt, RsVisibility, RsVisibilityOwner, RsVisible,
};

/// A named or a tuple field. The visibility of the fields of an enum variant is that of the
/// variant.
pub trait RsFieldDecl: RsOuterAttributeOwner + RsVisibilityOwner {
    fn type_reference(&self, db: &RoverDb) -> Option<PsiNode<RsTypeReference>>;
}

any_rs_enum! {
    $ dispatch_field_decl;
    /// An IntelliJ-Rust `RsFieldDecl`.
    AnyRsFieldDecl {
        NamedFieldDecl(RsNamedFieldDecl) = NAMED_FIELD_DECL,
        TupleFieldDecl(RsTupleFieldDecl) = TUPLE_FIELD_DECL,
    }
}

impl RsFieldDecl for PsiNode<RsNamedFieldDecl> {
    fn type_reference(&self, db: &RoverDb) -> Option<PsiNode<RsTypeReference>> {
        PsiNode::<RsNamedFieldDecl>::type_reference(self, db)
    }
}

impl RsFieldDecl for PsiNode<RsTupleFieldDecl> {
    fn type_reference(&self, db: &RoverDb) -> Option<PsiNode<RsTypeReference>> {
        PsiNode::<RsTupleFieldDecl>::type_reference(self, db)
    }
}

impl RsDocAndAttributeOwner for AnyRsFieldDecl {}

impl RsOuterAttributeOwner for AnyRsFieldDecl {}

impl RsVisible for AnyRsFieldDecl {
    fn visibility(&self, db: &RoverDb) -> RsVisibility {
        if let Some(AnyRsFieldsOwner::EnumVariant(variant)) = self.owner(db) {
            return variant.visibility(db);
        }
        dispatch_field_decl!(self, |it| it.visibility(db))
    }

    fn is_public(&self, db: &RoverDb) -> bool {
        if let Some(AnyRsFieldsOwner::EnumVariant(variant)) = self.owner(db) {
            return variant.is_public(db);
        }
        dispatch_field_decl!(self, |it| it.is_public(db))
    }
}

impl RsVisibilityOwner for AnyRsFieldDecl {}

impl RsFieldDecl for AnyRsFieldDecl {
    fn type_reference(&self, db: &RoverDb) -> Option<PsiNode<RsTypeReference>> {
        dispatch_field_decl!(self, |it| RsFieldDecl::type_reference(it, db))
    }
}

pub trait RsFieldDeclExt: RsFieldDecl {
    /// The struct or enum variant the field belongs to.
    fn owner(&self, db: &RoverDb) -> Option<AnyRsFieldsOwner>;
}

impl<T: RsFieldDecl + ?Sized> RsFieldDeclExt for T {
    fn owner(&self, db: &RoverDb) -> Option<AnyRsFieldsOwner> {
        self.stub_ancestor_strict(db)
    }
}

/// The escaped name of a field: the escaped name of a named field, the name of a tuple field.
/// Named fields have it as named elements.
pub trait RsFieldDeclEscapedNameExt {
    fn escaped_name(&self, db: &RoverDb) -> Option<String>;
}

impl RsFieldDeclEscapedNameExt for AnyRsFieldDecl {
    fn escaped_name(&self, db: &RoverDb) -> Option<String> {
        match self {
            AnyRsFieldDecl::NamedFieldDecl(it) => RsNamedElementExt::escaped_name(it, db),
            AnyRsFieldDecl::TupleFieldDecl(it) => RsFieldDeclEscapedNameExt::escaped_name(it, db),
        }
    }
}

impl RsFieldDeclEscapedNameExt for PsiNode<RsTupleFieldDecl> {
    fn escaped_name(&self, db: &RoverDb) -> Option<String> {
        RsTupleFieldDeclExt::name(self, db).map(String::from)
    }
}
