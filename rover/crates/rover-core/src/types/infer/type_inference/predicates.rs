//! Predicates of generic declarations.

use super::*;

const PREDICATES_KEY: CacheNs = CacheNs::new("PREDICATES_KEY");

/// Type-system views of a generic declaration (an item with generic parameters and bounds).
pub trait TypeInferenceRsGenericDeclarationExt {
    fn generics(&self, db: &RoverDb) -> Vec<TyTypeParameter>;

    fn const_generics(&self, db: &RoverDb) -> Vec<CtConstParameter>;

    fn bounds(&self, db: &RoverDb) -> Vec<TraitRef>;

    /// The explicit predicates of the declaration and its implicit `Sized` bounds; cached
    /// until the next Rust structure or PSI change.
    fn predicates(&self, db: &RoverDb) -> Arc<[Predicate]>;
}

impl TypeInferenceRsGenericDeclarationExt for AnyRsGenericDeclaration {
    fn generics(&self, db: &RoverDb) -> Vec<TyTypeParameter> {
        self.type_parameters(db)
            .iter()
            .map(|it| TyTypeParameter::named(db, it))
            .collect()
    }

    fn const_generics(&self, db: &RoverDb) -> Vec<CtConstParameter> {
        self.const_parameters(db)
            .iter()
            .map(|it| CtConstParameter::new(db, it))
            .collect()
    }

    fn bounds(&self, db: &RoverDb) -> Vec<TraitRef> {
        self.predicates(db)
            .iter()
            .filter_map(|it| match it {
                Predicate::Trait { trait_, .. } => Some(trait_.clone()),
                _ => None,
            })
            .collect()
    }

    fn predicates(&self, db: &RoverDb) -> Arc<[Predicate]> {
        let key = CacheKey::new(PREDICATES_KEY, self.node_key());
        let deps = rust_structure_or_any_psi_modification_tracker(db, self);
        db.cached(key, deps, || Arc::from(do_get_predicates(db, self)))
    }
}

fn do_get_predicates(db: &RoverDb, declaration: &AnyRsGenericDeclaration) -> Vec<Predicate> {
    let polybounds = |bounds: Option<PsiNode<RsTypeParamBounds>>| {
        bounds.map(|it| it.polybound_list(db)).unwrap_or_default()
    };

    let bounds = declaration.type_parameters(db).into_iter().flat_map(|it| {
        let self_ty = Ty::from(TyTypeParameter::named(db, &it));
        to_predicates(db, &polybounds(it.type_param_bounds(db)), &self_ty)
    });
    let where_bounds = declaration.where_preds(db).into_iter().flat_map(|it| {
        let Some(self_ty) = it.type_reference(db).map(|it| it.raw_type(db)) else {
            return Vec::new();
        };
        to_predicates(db, &polybounds(it.type_param_bounds(db)), &self_ty)
    });
    let assoc_types: Vec<TyProjection> = match declaration {
        AnyRsGenericDeclaration::TraitItem(trait_) => {
            RsTraitOrImplExt::expanded_members(trait_, db)
                .into_iter()
                .filter_map(|it| match it {
                    AnyRsAbstractable::TypeAlias(alias) => {
                        Some(TyProjection::value_of(db, alias.with_default_subst(db)))
                    }
                    _ => None,
                })
                .collect()
        }
        _ => Vec::new(),
    };
    let assoc_type_bounds = assoc_types.iter().flat_map(|it| {
        to_predicates(
            db,
            &polybounds(it.target.element.type_param_bounds(db)),
            &Ty::from(it.clone()),
        )
    });
    let explicit_predicates: Vec<PsiPredicate> = bounds
        .chain(where_bounds)
        .chain(assoc_type_bounds)
        .collect();

    let implicit_predicates = match KnownItemsRsElementExt::known_items(declaration, db).sized(db) {
        Some(sized) => {
            let sized_bounds: FxHashSet<&Ty> = explicit_predicates
                .iter()
                .filter_map(|it| match it {
                    PsiPredicate::Unbound(self_ty) => Some(self_ty),
                    PsiPredicate::Bound(Predicate::Trait { trait_, .. })
                        if trait_.trait_.element == sized =>
                    {
                        Some(&trait_.self_ty)
                    }
                    PsiPredicate::Bound(_) => None,
                })
                .collect();
            let sized_trait = sized.with_subst(db, &[]);
            TypeInferenceRsGenericDeclarationExt::generics(declaration, db)
                .into_iter()
                .map(Ty::from)
                .chain(assoc_types.iter().cloned().map(Ty::from))
                .filter(|it| !sized_bounds.contains(it))
                .map(|it| Predicate::trait_(TraitRef::new(it, sized_trait.clone())))
                .collect()
        }
        None => Vec::new(),
    };

    explicit_predicates
        .into_iter()
        .filter_map(|it| match it {
            PsiPredicate::Bound(predicate) => Some(predicate),
            PsiPredicate::Unbound(_) => None,
        })
        .chain(implicit_predicates)
        .collect()
}

fn to_predicates(
    db: &RoverDb,
    polybounds: &[PsiNode<RsPolybound>],
    self_ty: &Ty,
) -> Vec<PsiPredicate> {
    let mut predicates = Vec::new();
    for bound in polybounds {
        if bound.relaxes_sized(db) {
            // ?Sized
            predicates.push(PsiPredicate::Unbound(self_ty.clone()));
            continue;
        }
        let Some(trait_ref) = bound.bound(db).and_then(|it| it.trait_ref(db)) else {
            continue;
        };
        let Some(bound_trait) = trait_ref.resolve_to_bound_trait(db) else {
            continue;
        };
        let constness = if bound.has_const(db) {
            BoundConstness::ConstIfConst
        } else {
            BoundConstness::NotConst
        };
        predicates.push(PsiPredicate::Bound(Predicate::Trait {
            trait_: TraitRef::new(self_ty.clone(), bound_trait),
            constness,
        }));

        let bindings = trait_ref
            .path(db)
            .map(|path| path.assoc_type_bindings(db))
            .unwrap_or_default();
        for binding in bindings {
            let Some(assoc) = binding.resolve_to_bound_assoc_type(db) else {
                continue;
            };
            let projection_ty =
                Ty::from(TyProjection::value_of_with_type(db, self_ty.clone(), assoc));
            match binding.type_reference(db) {
                // T: Iterator<Item = Foo>
                //             ~~~~~~~~~~ expands to predicate `T::Item = Foo`
                Some(type_reference) => predicates.push(PsiPredicate::Bound(Predicate::Equate {
                    ty1: projection_ty,
                    ty2: type_reference.raw_type(db),
                })),
                // T: Iterator<Item: Debug>
                //             ~~~~~~~~~~~ equivalent to `T::Item: Debug`
                None => predicates.extend(to_predicates(
                    db,
                    &binding.polybound_list(db),
                    &projection_ty,
                )),
            }
        }
    }
    predicates
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum PsiPredicate {
    Bound(Predicate),
    Unbound(Ty),
}
