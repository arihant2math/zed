//! Precise capturing (`impl Trait + use<'a, T>`) and the lifetime capture rules of return
//! position `impl Trait`.

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsConstParameter, RsFunction, RsLifetime, RsLifetimeParameter, RsPath, RsPreciseCapturing,
    RsTraitType, RsTypeParameter, RsTypeReference,
};

use crate::psi::element::{AnyRsElement, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{
    AnyRsGenericDeclaration, RsAbstractableExt, RsAbstractableOwner, RsElementPsiElementExt,
    RsGenericDeclarationExt, RsReferenceElement, RsTraitTypeExt,
};

/// A generic parameter named in a `use<..>` bound.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreciseCapturingArg {
    Lifetime(PsiNode<RsLifetime>),
    Path(PsiNode<RsPath>),
}

impl PreciseCapturingArg {
    pub fn psi(&self) -> PsiNode<RsNode> {
        match self {
            PreciseCapturingArg::Lifetime(lifetime) => lifetime.psi(),
            PreciseCapturingArg::Path(path) => path.psi(),
        }
    }

    /// The element the argument refers to.
    pub fn resolve(&self, db: &RoverDb) -> Option<AnyRsElement> {
        match self {
            PreciseCapturingArg::Lifetime(lifetime) => lifetime.reference(db)?.resolve(db),
            PreciseCapturingArg::Path(path) => path.reference(db)?.resolve(db),
        }
    }
}

pub trait RsPreciseCapturingExt {
    /// The arguments in source order.
    fn args(&self, db: &RoverDb) -> Vec<PreciseCapturingArg>;

    /// The `impl Trait` type bounded by `use<..>`, if it is one.
    fn impl_trait_type(&self, db: &RoverDb) -> Option<PsiNode<RsTraitType>>;
}

impl RsPreciseCapturingExt for PsiNode<RsPreciseCapturing> {
    fn args(&self, db: &RoverDb) -> Vec<PreciseCapturingArg> {
        self.syntax(db)
            .children()
            .filter_map(|child| {
                if let Some(lifetime) = RsLifetime::cast(child.clone()) {
                    Some(PreciseCapturingArg::Lifetime(PsiNode::new(lifetime)))
                } else {
                    RsPath::cast(child).map(|path| PreciseCapturingArg::Path(PsiNode::new(path)))
                }
            })
            .collect()
    }

    fn impl_trait_type(&self, db: &RoverDb) -> Option<PsiNode<RsTraitType>> {
        self.parent(db)?
            .cast::<RsTraitType>()
            .filter(|trait_type| trait_type.is_impl(db))
    }
}

/// The generic parameters an `impl Trait` in the return type of a function can refer to: those
/// of the function and of its trait or impl, outermost first.
#[derive(Debug, Clone, Default)]
pub struct InScopeGenericParameters {
    pub lifetimes: Vec<PsiNode<RsLifetimeParameter>>,
    pub types: Vec<PsiNode<RsTypeParameter>>,
    pub consts: Vec<PsiNode<RsConstParameter>>,
}

impl InScopeGenericParameters {
    pub fn of(db: &RoverDb, function: &PsiNode<RsFunction>) -> InScopeGenericParameters {
        let mut parameters = InScopeGenericParameters::default();
        let owner = match function.owner(db) {
            RsAbstractableOwner::Trait(trait_) => Some(AnyRsGenericDeclaration::from(trait_)),
            RsAbstractableOwner::Impl { impl_, .. } => Some(AnyRsGenericDeclaration::from(impl_)),
            RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => None,
        };
        let declarations = owner
            .into_iter()
            .chain([AnyRsGenericDeclaration::from(function.clone())]);
        for declaration in declarations {
            parameters
                .lifetimes
                .extend(declaration.lifetime_parameters(db));
            parameters.types.extend(declaration.type_parameters(db));
            parameters.consts.extend(declaration.const_parameters(db));
        }
        parameters
    }
}

pub trait RsTraitTypeCapturesExt {
    /// The `use<..>` bounds of `impl Trait`; more than one is an error.
    fn precise_capturings(&self, db: &RoverDb) -> Vec<PsiNode<RsPreciseCapturing>>;

    /// The function this `impl Trait` is a return position `impl Trait` of, including
    /// `impl Trait` nested in the return type, like `impl Iterator<Item = impl Sized>`.
    fn rpit_function(&self, db: &RoverDb) -> Option<PsiNode<RsFunction>>;

    /// The lifetime parameters in scope captured by a return position `impl Trait`: the ones
    /// listed in `use<..>` if present. Otherwise all of them in edition 2024, in traits and in
    /// trait impls, and only those mentioned in the bounds in earlier editions. `None` if the
    /// type is not a return position `impl Trait`.
    fn captured_lifetime_parameters(
        &self,
        db: &RoverDb,
    ) -> Option<Vec<PsiNode<RsLifetimeParameter>>>;
}

impl RsTraitTypeCapturesExt for PsiNode<RsTraitType> {
    fn precise_capturings(&self, db: &RoverDb) -> Vec<PsiNode<RsPreciseCapturing>> {
        self.syntax(db)
            .children()
            .filter_map(RsPreciseCapturing::cast)
            .map(PsiNode::new)
            .collect()
    }

    fn rpit_function(&self, db: &RoverDb) -> Option<PsiNode<RsFunction>> {
        if !self.is_impl(db) {
            return None;
        }
        for parent in self.ancestors(db).skip(1) {
            match parent.kind() {
                SyntaxKind::RET_TYPE => {
                    if let Some(function) = parent.parent(db).and_then(|it| it.cast::<RsFunction>())
                    {
                        return Some(function);
                    }
                }
                SyntaxKind::TYPE_ARGUMENT_LIST
                | SyntaxKind::ASSOC_TYPE_BINDING
                | SyntaxKind::PATH
                | SyntaxKind::TRAIT_REF
                | SyntaxKind::BOUND
                | SyntaxKind::POLYBOUND => {}
                SyntaxKind::FN_POINTER_TYPE => return None,
                _ if RsTypeReference::can_cast(parent.raw_kind()) => {}
                _ => return None,
            }
        }
        None
    }

    fn captured_lifetime_parameters(
        &self,
        db: &RoverDb,
    ) -> Option<Vec<PsiNode<RsLifetimeParameter>>> {
        let function = self.rpit_function(db)?;
        let in_scope = InScopeGenericParameters::of(db, &function).lifetimes;
        let mentioned: Vec<AnyRsElement> = match self.precise_capturings(db).first() {
            Some(precise_capturing) => precise_capturing
                .args(db)
                .iter()
                .filter(|arg| matches!(arg, PreciseCapturingArg::Lifetime(_)))
                .filter_map(|arg| arg.resolve(db))
                .collect(),
            None if captures_all_lifetimes_by_default(db, &function) => return Some(in_scope),
            None => lifetimes_in_bounds(db, self)
                .iter()
                .filter_map(|lifetime| lifetime.reference(db)?.resolve(db))
                .collect(),
        };
        Some(
            in_scope
                .into_iter()
                .filter(|parameter| mentioned.contains(&AnyRsElement::from(parameter.clone())))
                .collect(),
        )
    }
}

/// Whether a return position `impl Trait` of `function` without `use<..>` captures all lifetime
/// parameters in scope rather than only those mentioned in its bounds.
pub fn captures_all_lifetimes_by_default(db: &RoverDb, function: &PsiNode<RsFunction>) -> bool {
    match function.owner(db) {
        RsAbstractableOwner::Trait(_) => true,
        RsAbstractableOwner::Impl { is_inherent, .. } if !is_inherent => true,
        _ => function.is_at_least_edition_2024(db),
    }
}

/// The lifetimes written in the bounds of `trait_type`, outside of `use<..>`.
pub fn lifetimes_in_bounds(
    db: &RoverDb,
    trait_type: &PsiNode<RsTraitType>,
) -> Vec<PsiNode<RsLifetime>> {
    trait_type
        .syntax(db)
        .descendants()
        .filter(|node| {
            !node
                .ancestors()
                .any(|it| it.kind() == SyntaxKind::PRECISE_CAPTURING.raw())
        })
        .filter_map(RsLifetime::cast)
        .map(PsiNode::new)
        .collect()
}
