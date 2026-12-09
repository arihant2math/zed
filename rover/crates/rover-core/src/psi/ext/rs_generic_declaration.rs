//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsGenericDeclaration.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::nodes::{
    RsConstParameter, RsEnumItem, RsFunction, RsImplItem, RsLifetimeParameter, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeParameter, RsTypeParameterList, RsWhereClause,
    RsWherePred,
};

use crate::psi::element::{PsiNode, RsElement};
use crate::psi::ext::AnyRsGenericParameter;
use crate::types::BoundElement;
use crate::types::substitution::Substitution;
use crate::types::ty::Ty;

/// An element that can have generic parameters and a where clause.
pub trait RsGenericDeclaration: RsElement {
    fn type_parameter_list(&self, db: &RoverDb) -> Option<PsiNode<RsTypeParameterList>> {
        self.psi()
            .stub_child(db, |node| support::child(node.syntax()))
    }

    fn where_clause(&self, db: &RoverDb) -> Option<PsiNode<RsWhereClause>> {
        self.psi()
            .stub_child(db, |node| support::child(node.syntax()))
    }
}

any_rs_enum! {
    /// An IntelliJ-Rust `RsGenericDeclaration`.
    AnyRsGenericDeclaration {
        Function(RsFunction) = FUNCTION,
        StructItem(RsStructItem) = STRUCT_ITEM,
        EnumItem(RsEnumItem) = ENUM_ITEM,
        TraitItem(RsTraitItem) = TRAIT_ITEM,
        ImplItem(RsImplItem) = IMPL_ITEM,
        TraitAlias(RsTraitAlias) = TRAIT_ALIAS,
        TypeAlias(RsTypeAlias) = TYPE_ALIAS,
    }
}

impl RsGenericDeclaration for PsiNode<RsFunction> {}

impl RsGenericDeclaration for PsiNode<RsStructItem> {}

impl RsGenericDeclaration for PsiNode<RsEnumItem> {}

impl RsGenericDeclaration for PsiNode<RsTraitItem> {}

impl RsGenericDeclaration for PsiNode<RsImplItem> {}

impl RsGenericDeclaration for PsiNode<RsTraitAlias> {}

impl RsGenericDeclaration for PsiNode<RsTypeAlias> {}

impl RsGenericDeclaration for AnyRsGenericDeclaration {}

pub trait RsGenericDeclarationExt: RsGenericDeclaration {
    fn get_generic_parameters(
        &self,
        db: &RoverDb,
        include_lifetimes: bool,
        include_types: bool,
        include_consts: bool,
    ) -> Vec<AnyRsGenericParameter>;

    fn type_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsTypeParameter>> {
        self.type_parameter_list(db)
            .map(|list| list.type_parameter_list(db))
            .unwrap_or_default()
    }

    fn lifetime_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsLifetimeParameter>> {
        self.type_parameter_list(db)
            .map(|list| list.lifetime_parameter_list(db))
            .unwrap_or_default()
    }

    fn const_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsConstParameter>> {
        self.type_parameter_list(db)
            .map(|list| list.const_parameter_list(db))
            .unwrap_or_default()
    }

    /// The type and const parameters without defaults.
    fn required_generic_parameters(&self, db: &RoverDb) -> Vec<AnyRsGenericParameter>;

    /// The where predicates, of all where clauses for associated type aliases of impls.
    fn where_preds(&self, db: &RoverDb) -> Vec<PsiNode<RsWherePred>>;

    /// The element bound to `subst` for its type parameters, defaults filling the missing
    /// trailing ones.
    fn with_subst(&self, db: &RoverDb, subst: &[Ty]) -> BoundElement<Self>
    where
        Self: Sized + Clone;

    /// The element bound to its own generic parameters.
    fn with_default_subst(&self, db: &RoverDb) -> BoundElement<Self>
    where
        Self: Sized + Clone,
    {
        BoundElement::with_subst(self.clone(), default_substitution(db, self))
    }
}

impl<T: RsGenericDeclaration + ?Sized> RsGenericDeclarationExt for T {
    fn get_generic_parameters(
        &self,
        db: &RoverDb,
        include_lifetimes: bool,
        include_types: bool,
        include_consts: bool,
    ) -> Vec<AnyRsGenericParameter> {
        todo!()
    }

    fn required_generic_parameters(&self, db: &RoverDb) -> Vec<AnyRsGenericParameter> {
        todo!()
    }

    fn where_preds(&self, db: &RoverDb) -> Vec<PsiNode<RsWherePred>> {
        todo!()
    }

    fn with_subst(&self, db: &RoverDb, subst: &[Ty]) -> BoundElement<T>
    where
        T: Sized + Clone,
    {
        todo!()
    }
}

/// The substitution mapping every generic parameter of `item` to itself.
fn default_substitution<T: RsGenericDeclaration + ?Sized>(db: &RoverDb, item: &T) -> Substitution {
    todo!()
}
