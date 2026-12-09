//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsGenericDeclaration.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstNode, support};
use rover_syntax::generated::nodes::{
    RsConstParameter, RsEnumItem, RsFunction, RsImplItem, RsLifetimeParameter, RsStructItem,
    RsTraitAlias, RsTraitItem, RsTypeAlias, RsTypeParameter, RsTypeParameterList, RsWhereClause,
    RsWherePred,
};

use crate::psi::element::{AnyRsNamedElement, FromPsiNode, PsiNode, RsElement};
use crate::psi::ext::{
    AnyRsGenericParameter, RsAbstractableExt, RsAbstractableOwner, RsNamedElement,
    RsTypeParameterListExt,
};
use crate::types::BoundElement;
use crate::types::consts::const_::{Const, CtConstParameter};
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::regions::{ReEarlyBound, Region};
use crate::types::substitution::{FxIndexMap, Substitution, TypeSubstExt};
use crate::types::ty::{Ty, TyTypeParameter};
use smol_str::SmolStr;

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
        self.type_parameter_list(db)
            .map(|list| {
                list.get_generic_parameters(db, include_lifetimes, include_types, include_consts)
            })
            .unwrap_or_default()
    }

    fn required_generic_parameters(&self, db: &RoverDb) -> Vec<AnyRsGenericParameter> {
        self.get_generic_parameters(db, true, true, true)
            .into_iter()
            .filter(|it| match it {
                AnyRsGenericParameter::TypeParameter(it) => it.type_reference(db).is_none(),
                AnyRsGenericParameter::ConstParameter(it) => it.expr(db).is_none(),
                AnyRsGenericParameter::LifetimeParameter(_) => false,
            })
            .collect()
    }

    fn where_preds(&self, db: &RoverDb) -> Vec<PsiNode<RsWherePred>> {
        let type_alias = self
            .psi()
            .cast::<RsTypeAlias>()
            .filter(|it| matches!(it.owner(db), RsAbstractableOwner::Impl { .. }));
        match type_alias {
            Some(alias) => alias
                .where_clause_list(db)
                .into_iter()
                .flat_map(|it| it.where_pred_list(db))
                .collect(),
            None => self
                .where_clause(db)
                .map(|it| it.where_pred_list(db))
                .unwrap_or_default(),
        }
    }

    fn with_subst(&self, db: &RoverDb, subst: &[Ty]) -> BoundElement<T>
    where
        T: Sized + Clone,
    {
        let type_parameters = self.type_parameters(db);
        let non_default_count = type_parameters
            .iter()
            .take_while(|it| it.type_reference(db).is_none())
            .count();
        let substitution = if subst.len() < non_default_count || subst.len() > type_parameters.len()
        {
            let name = AnyRsNamedElement::from_psi_node(self.psi())
                .and_then(|it| it.name(db))
                .unwrap_or_else(|| SmolStr::new_static("unnamed"));
            tracing::warn!(
                "Item `{name}` has {} type parameters but received {} types for substitution",
                type_parameters.len(),
                subst.len()
            );
            Substitution::empty()
        } else {
            type_parameters
                .iter()
                .enumerate()
                .map(|(i, par)| {
                    let param_ty = TyTypeParameter::named(db, par);
                    let ty = subst
                        .get(i)
                        .cloned()
                        .or_else(|| par.type_reference(db).map(|it| it.raw_type(db)))
                        .unwrap_or_else(|| Ty::from(param_ty.clone()));
                    (param_ty, ty)
                })
                .collect::<FxIndexMap<_, _>>()
                .to_type_subst()
        };
        BoundElement::with_subst(self.clone(), substitution)
    }
}

/// The substitution mapping every generic parameter of `item` to itself.
fn default_substitution<T: RsGenericDeclaration + ?Sized>(db: &RoverDb, item: &T) -> Substitution {
    let type_subst = item
        .type_parameters(db)
        .iter()
        .map(|it| {
            let parameter = TyTypeParameter::named(db, it);
            (parameter.clone(), Ty::from(parameter))
        })
        .collect();
    let region_subst = item
        .lifetime_parameters(db)
        .iter()
        .map(|it| {
            let parameter = ReEarlyBound::new(db, it);
            (parameter.clone(), Region::from(parameter))
        })
        .collect();
    let const_subst = item
        .const_parameters(db)
        .iter()
        .map(|it| {
            let parameter = CtConstParameter::new(db, it);
            (parameter.clone(), Const::from(parameter))
        })
        .collect();
    Substitution::new(type_subst, region_subst, const_subst)
}
