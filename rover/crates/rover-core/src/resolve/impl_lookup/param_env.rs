//! Parameter environments: the where-clause bounds in scope.

use super::*;

/// When type checking, the `ParamEnv` tracks details about the set of where-clauses that are
/// in scope at this particular point.
///
/// The `ParamEnv` of an associated item (method) also contains the bounds of its trait/impl.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParamEnv {
    Simple(SimpleParamEnv),
    Lazy(LazyParamEnv),
}

impl ParamEnv {
    pub const EMPTY: ParamEnv = ParamEnv::Simple(SimpleParamEnv {
        caller_bounds: Vec::new(),
    });

    pub fn bounds_for(&self, db: &RoverDb, ty: &Ty) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        match self {
            ParamEnv::Simple(env) => env.bounds_for(db, ty),
            ParamEnv::Lazy(env) => env.bounds_for(db, ty),
        }
    }

    /// The param env of `decl`, including the bounds of its trait or impl, with normalized
    /// associated types.
    pub fn build_for(db: &RoverDb, decl: &AnyRsItemElement) -> ParamEnv {
        let mut raw_bounds = Vec::new();
        if let Some(generic_decl) = AnyRsGenericDeclaration::from_psi_node(decl.psi()) {
            raw_bounds.extend(generic_decl.bounds(db));
            if let AnyRsGenericDeclaration::TraitItem(trait_) = &generic_decl {
                raw_bounds.push(TraitRef::new(
                    Ty::from(TyTypeParameter::self_()),
                    trait_.with_default_subst(db),
                ));
            }
        }
        if let Some(abstractable) = AnyRsAbstractable::from_psi_node(decl.psi()) {
            match abstractable.owner(db) {
                RsAbstractableOwner::Trait(trait_) => {
                    raw_bounds.push(TraitRef::new(
                        Ty::from(TyTypeParameter::self_()),
                        trait_.with_default_subst(db),
                    ));
                    raw_bounds.extend(AnyRsGenericDeclaration::from(trait_).bounds(db));
                }
                RsAbstractableOwner::Impl { impl_, .. } => {
                    raw_bounds.extend(AnyRsGenericDeclaration::from(impl_).bounds(db));
                }
                RsAbstractableOwner::Free | RsAbstractableOwner::Foreign => {}
            }
        }
        let raw_bounds = distinct(raw_bounds.iter().flat_map(|it| it.flatten_hierarchy(db)));

        if raw_bounds.len() <= 1 {
            return if raw_bounds.is_empty() {
                ParamEnv::EMPTY
            } else {
                ParamEnv::Simple(SimpleParamEnv::new(raw_bounds))
            };
        }

        let lookup = ImplLookup::new(
            db,
            decl.containing_crate(db),
            decl.known_items(db),
            ParamEnv::Simple(SimpleParamEnv::new(raw_bounds.clone())),
            None,
            TypeInferenceOptions::default(),
        );
        let ctx = lookup.ctx();
        let bounds = raw_bounds
            .iter()
            .map(|it| {
                let normalized = ctx.normalize_associated_types_in(&lookup, it, 0);
                ctx.fulfill
                    .register_predicate_obligations(ctx, normalized.obligations);
                normalized.value
            })
            .collect::<Vec<_>>();
        ctx.fulfill.select_where_possible(ctx, &lookup);

        ParamEnv::Simple(SimpleParamEnv::new(
            bounds.iter().map(|it| ctx.fully_resolve(it)).collect(),
        ))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SimpleParamEnv {
    caller_bounds: Vec<TraitRef>,
}

impl SimpleParamEnv {
    pub fn new(caller_bounds: Vec<TraitRef>) -> SimpleParamEnv {
        SimpleParamEnv { caller_bounds }
    }

    pub fn bounds_for(&self, _db: &RoverDb, ty: &Ty) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        self.caller_bounds
            .iter()
            .filter(|it| it.self_ty.is_equivalent_to(Some(ty)))
            .map(|it| it.trait_.clone())
            .collect()
    }
}

/// A param env computing the bounds of type parameters on demand. It is used inside trait
/// bounds and impl signatures, where computing the bounds eagerly leads to infinite recursion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LazyParamEnv {
    parent_item: AnyRsGenericDeclaration,
}

impl LazyParamEnv {
    pub fn new(parent_item: AnyRsGenericDeclaration) -> LazyParamEnv {
        LazyParamEnv { parent_item }
    }

    pub fn bounds_for(&self, db: &RoverDb, ty: &Ty) -> Vec<BoundElement<PsiNode<RsTraitItem>>> {
        let TyKind::TypeParameter(type_parameter) = ty.kind() else {
            return Vec::new();
        };
        let where_preds = || {
            self.parent_item
                .where_clause(db)
                .map(|it| it.where_pred_list(db))
                .unwrap_or_default()
        };
        let pred_path = |pred: &PsiNode<rover_syntax::generated::nodes::RsWherePred>| {
            pred.type_reference(db)
                .map(|it| it.skip_parens(db))
                .and_then(|it| it.cast::<RsPathType>())
                .and_then(|it| it.path(db))
        };
        let preds = match &type_parameter.parameter {
            TypeParameter::Named(parameter) => {
                if parameter.owner(db).as_ref() != Some(&self.parent_item) {
                    where_preds()
                        .into_iter()
                        .filter(|pred| {
                            pred_path(pred)
                                .and_then(|path| path.reference(db))
                                .and_then(|reference| reference.resolve(db))
                                .is_some_and(|it| it.node_key() == parameter.node_key())
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            }
            TypeParameter::Self_ => {
                if AnyRsTraitOrImpl::from_psi_node(self.parent_item.psi()).is_none() {
                    where_preds()
                        .into_iter()
                        .filter(|pred| {
                            pred_path(pred)
                                .is_some_and(|path| path.path_kind(db) == PathKind::CSelf)
                        })
                        .collect()
                } else {
                    Vec::new()
                }
            }
        };
        let additional_bounds = preds
            .into_iter()
            .flat_map(|pred| {
                pred.type_param_bounds(db)
                    .map(|it| it.polybound_list(db))
                    .unwrap_or_default()
            })
            .filter_map(|polybound| {
                if polybound.relaxes_sized(db) {
                    return None;
                }
                polybound
                    .bound(db)?
                    .trait_ref(db)?
                    .resolve_to_bound_trait(db)
            });
        #[allow(deprecated)]
        let mut bounds = type_parameter.get_trait_bounds_transitively(db);
        bounds.extend(additional_bounds);
        distinct(bounds)
    }
}
