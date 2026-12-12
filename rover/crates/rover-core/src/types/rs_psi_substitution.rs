//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/RsPsiSubstitution.kt

use std::convert::Infallible;

use rover_syntax::generated::nodes::{
    RsConstParameter, RsExpr, RsLifetime, RsLifetimeParameter, RsTypeAlias, RsTypeParameter,
    RsTypeReference,
};

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::types::substitution::FxIndexMap;
use crate::types::ty::ty::Ty;

/// Similar to [`Substitution`](crate::types::substitution::Substitution), but maps PSI to PSI
/// instead of [`Ty`] to [`Ty`].
#[derive(Debug, Clone, Default)]
pub struct RsPsiSubstitution {
    pub type_subst: FxIndexMap<PsiNode<RsTypeParameter>, Value<TypeValue, TypeDefault>>,
    pub region_subst:
        FxIndexMap<PsiNode<RsLifetimeParameter>, Value<PsiNode<RsLifetime>, Infallible>>,
    pub const_subst: FxIndexMap<PsiNode<RsConstParameter>, Value<AnyRsElement, PsiNode<RsExpr>>>,
    pub assoc: FxIndexMap<PsiNode<RsTypeAlias>, AssocValue>,
}

impl RsPsiSubstitution {
    pub fn new(
        type_subst: FxIndexMap<PsiNode<RsTypeParameter>, Value<TypeValue, TypeDefault>>,
        region_subst: FxIndexMap<
            PsiNode<RsLifetimeParameter>,
            Value<PsiNode<RsLifetime>, Infallible>,
        >,
        const_subst: FxIndexMap<PsiNode<RsConstParameter>, Value<AnyRsElement, PsiNode<RsExpr>>>,
        assoc: FxIndexMap<PsiNode<RsTypeAlias>, AssocValue>,
    ) -> RsPsiSubstitution {
        RsPsiSubstitution {
            type_subst,
            region_subst,
            const_subst,
            assoc,
        }
    }
}

/// The value of a generic parameter: `P` if it is given explicitly, `D` if the parameter's
/// default is used.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(clippy::enum_variant_names)]
pub enum Value<P, D> {
    RequiredAbsent,
    OptionalAbsent,
    Present(P),
    DefaultValue(D),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TypeValue {
    /// `Foo<T>`
    InAngles(PsiNode<RsTypeReference>),
    /// `Fn(A, B)`
    FnSugar(Vec<Option<PsiNode<RsTypeReference>>>),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TypeDefault {
    pub value: PsiNode<RsTypeReference>,
    pub self_ty: Option<Ty>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AssocValue {
    Present(PsiNode<RsTypeReference>),
    /// The implicit `Output = ()` of `Fn(A, B)`.
    FnSugarImplicitRet,
}
