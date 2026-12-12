//! Resolution of fields, methods and associated items.

use super::*;

pub fn process_dot_expr_resolve_variants(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver_type: &Ty,
    context: &AnyRsElement,
    processor: &mut dyn RsResolveProcessorBase<AnyDotExprResolveVariant>,
) -> bool {
    let mut field_processor =
        processor.wrap_with_mapper(|it: FieldResolveVariant| AnyDotExprResolveVariant::from(it));
    if process_field_expr_resolve_variants(db, lookup, receiver_type, &mut field_processor) {
        return true;
    }
    let mut method_processor =
        processor.wrap_with_mapper(|it: MethodResolveVariant| AnyDotExprResolveVariant::from(it));
    process_method_declarations_with_deref(
        db,
        lookup,
        receiver_type,
        context,
        &mut method_processor,
    )
}

pub fn process_field_expr_resolve_variants(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver_type: &Ty,
    original_processor: &mut dyn RsResolveProcessorBase<FieldResolveVariant>,
) -> bool {
    let mut autoderef = lookup.coercion_sequence(receiver_type.clone());
    while let Some(ty) = autoderef.next() {
        let TyKind::Adt(adt) = ty.kind() else {
            continue;
        };
        let AnyRsStructOrEnumItemElement::StructItem(struct_) = &adt.item else {
            continue;
        };
        let autoderef = &autoderef;
        let mut processor =
            original_processor.wrap_with_mapper(|it: AnyScopeEntry| FieldResolveVariant {
                name: SmolStr::new(it.name()),
                element: it.element(),
                self_ty: ty.clone(),
                deref_steps: autoderef.steps(),
                obligations: autoderef.obligations(),
            });
        if process_field_declarations(db, &struct_.clone().into(), &mut processor) {
            return true;
        }
    }
    false
}

pub fn process_struct_literal_field_resolve_variants(
    db: &RoverDb,
    field: &PsiNode<RsStructLiteralField>,
    is_completion: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let resolved = field
        .parent_struct_literal(db)
        .path(db)
        .and_then(|path| path.reference(db))
        .and_then(|reference| reference.deep_resolve(db))
        .and_then(|it| AnyRsFieldsOwner::from_psi_node(it.psi()));
    if let Some(resolved) = resolved
        && process_field_declarations(db, &resolved, processor)
    {
        return true;
    }
    if !is_completion && field.syntax_node(db).expr().is_none() {
        process_nested_scopes_upwards(db, field, VALUES, processor);
    }
    false
}

pub fn process_struct_pattern_field_resolve_variants(
    db: &RoverDb,
    field: &PsiNode<RsPatFieldFull>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let resolved = field
        .parent_struct_pattern(db)
        .syntax_node(db)
        .path()
        .map(PsiNode::new)
        .and_then(|path| path.reference(db))
        .and_then(|reference| reference.deep_resolve(db));
    let Some(resolved_struct) = resolved.and_then(|it| AnyRsFieldsOwner::from_psi_node(it.psi()))
    else {
        return false;
    };
    process_field_declarations(db, &resolved_struct, processor)
}

pub fn process_method_call_expr_resolve_variants(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver_type: &Ty,
    context: &AnyRsElement,
    processor: &mut RsMethodResolveProcessor<'_>,
) -> bool {
    process_method_declarations_with_deref(db, lookup, receiver_type, context, processor)
}

pub(super) fn process_field_declarations(
    db: &RoverDb,
    struct_: &AnyRsFieldsOwner,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    struct_.fields(db).into_iter().any(|field| {
        let name = match &field {
            AnyRsFieldDecl::NamedFieldDecl(field) => field.name(db),
            AnyRsFieldDecl::TupleFieldDecl(field) => RsTupleFieldDeclExt::name(field, db),
        };
        let Some(name) = name else {
            return false;
        };
        processor.process_simple(&name, VALUES, field)
    })
}

fn process_method_declarations_with_deref(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    receiver: &Ty,
    context: &AnyRsElement,
    processor: &mut RsMethodResolveProcessor<'_>,
) -> bool {
    let mut prev_ty: Option<Ty> = None;
    for (i, ty) in lookup.coercion_sequence(receiver.clone()).enumerate() {
        let ty_is_suitable_for_method_call =
            !ty.is_unknown() && !matches!(ty.kind(), TyKind::Infer(TyInfer::TyVar(_)));
        let prev_mutability = prev_ty.as_ref().and_then(|it| match it.kind() {
            TyKind::Reference(reference) => Some(reference.mutability),
            _ => None,
        });
        let with_auto_borrow = prev_mutability.is_none_or(|it| it == Mutability::Mutable)
            && ty_is_suitable_for_method_call;
        let with_auto_borrow_mut = prev_mutability.is_none_or(|it| it == Mutability::Immutable)
            && ty_is_suitable_for_method_call;

        let found = {
            let mut method_processor =
                processor.wrap_with_non_null_mapper(|e: AssocItemScopeEntry| {
                    let AnyRsAbstractable::Function(element) = &e.element else {
                        return None;
                    };
                    // `has_self_parameters` is used instead of `is_method` because the item
                    // is known to be an associated item, so a function with a self parameter
                    // is a method. Also, this place is very hot and `has_self_parameters` is
                    // cheaper than `is_method`.
                    if !element.has_self_parameters(db) {
                        return None;
                    }
                    let auto_borrow = matches!(
                        e.self_ty.kind(),
                        TyKind::Reference(reference) if reference.referenced.ptr_eq(&ty)
                    );
                    let self_parameter_is_not_ref =
                        element.self_parameter(db).is_some_and(|it| !it.is_ref(db));
                    if !auto_borrow || self_parameter_is_not_ref {
                        Some(MethodResolveVariant {
                            name: e.name.clone(),
                            element: element.clone(),
                            self_ty: e.self_ty.clone(),
                            deref_count: i,
                            source: e.source.clone(),
                        })
                    } else {
                        None
                    }
                });
            process_associated_items(db, lookup, &ty, VALUES, context, &mut method_processor)
                || with_auto_borrow
                    && process_associated_items(
                        db,
                        lookup,
                        &Ty::new(TyKind::Reference(TyReference::new(
                            ty.clone(),
                            Mutability::Immutable,
                        ))),
                        VALUES,
                        context,
                        &mut method_processor,
                    )
                || with_auto_borrow_mut
                    && process_associated_items(
                        db,
                        lookup,
                        &Ty::new(TyKind::Reference(TyReference::new(
                            ty.clone(),
                            Mutability::Mutable,
                        ))),
                        VALUES,
                        context,
                        &mut method_processor,
                    )
        };
        if found {
            return true;
        }
        prev_ty = Some(ty);
    }
    false
}

fn process_associated_items(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    type_: &Ty,
    ns: Namespaces,
    context: &AnyRsElement,
    processor: &mut dyn RsResolveProcessorBase<AssocItemScopeEntry>,
) -> bool {
    let Some(ns_filter) = assoc_members_ns_filter(ns) else {
        return false;
    };

    let trait_bounds = matches!(type_.kind(), TyKind::TypeParameter(_))
        .then(|| lookup.get_env_bound_transitively_for(type_));
    let mut visited_inherent: FxHashMap<SmolStr, AnyRsAbstractable> = FxHashMap::default();
    let context_mod = OnceCell::new();

    for trait_or_impl in lookup.find_impls_and_traits(type_) {
        let is_inherent = trait_or_impl.is_inherent();
        let members = trait_or_impl.impl_and_trait_expanded_members(db);

        for (name, member) in entries_with_names(&members, processor.names()) {
            if !ns_filter(member) {
                continue;
            }

            // Inherent impl members (`impl Foo {}`) win over trait impl members
            // (`impl T for Foo {}`). `find_impls_and_traits` places inherent impls first.
            if is_inherent {
                visited_inherent.insert(name.clone(), member.clone());
            } else if let Some(inherent) = visited_inherent.get(name)
                && context_mod
                    .get_or_init(|| context.containing_mod(db))
                    .as_ref()
                    .is_some_and(|it| inherent.is_visible_from(db, it))
            {
                continue;
            }

            let namespaces = assoc_member_namespaces(member);
            let result = match (&trait_bounds, &trait_or_impl) {
                (Some(trait_bounds), TraitImplSource::TraitBound { value, .. }) => {
                    // Retrieves the trait subst of an associated type like
                    //   trait SliceIndex<T> { type Output; }
                    //   fn get<I: SliceIndex<S>>(index: I) -> I::Output
                    // The resulting subst contains the mapping T => S.
                    trait_bounds
                        .iter()
                        .filter(|it| &it.element == value)
                        .any(|it| {
                            processor.process(AssocItemScopeEntry::new(
                                name.clone(),
                                member.clone(),
                                namespaces,
                                it.subst.clone(),
                                type_.clone(),
                                trait_or_impl.clone(),
                            ))
                        })
                }
                _ => processor.process(AssocItemScopeEntry::new(
                    name.clone(),
                    member.clone(),
                    namespaces,
                    Substitution::empty(),
                    type_.clone(),
                    trait_or_impl.clone(),
                )),
            };
            if result {
                return true;
            }
        }
    }
    false
}

fn any_member(_: &AnyRsAbstractable) -> bool {
    true
}

fn is_type_alias_member(member: &AnyRsAbstractable) -> bool {
    matches!(member, AnyRsAbstractable::TypeAlias(_))
}

fn is_value_member(member: &AnyRsAbstractable) -> bool {
    !is_type_alias_member(member)
}

pub(super) fn assoc_members_ns_filter(ns: Namespaces) -> Option<fn(&AnyRsAbstractable) -> bool> {
    match (ns.contains(TYPES), ns.contains(VALUES)) {
        (true, true) => Some(any_member),
        (true, false) => Some(is_type_alias_member),
        (false, true) => Some(is_value_member),
        (false, false) => None,
    }
}

pub(super) fn assoc_member_namespaces(member: &AnyRsAbstractable) -> Namespaces {
    match member {
        AnyRsAbstractable::TypeAlias(_) => TYPES,
        AnyRsAbstractable::Function(_) | AnyRsAbstractable::Constant(_) => VALUES,
    }
}

/// The members named one of `names`, or all members if `names` is `None` or empty.
fn entries_with_names<'a>(
    members: &'a MembersByName,
    names: Option<&FxHashSet<SmolStr>>,
) -> Vec<(&'a SmolStr, &'a AnyRsAbstractable)> {
    let flatten = |(name, list): (&'a SmolStr, &'a Vec<AnyRsAbstractable>)| {
        list.iter().map(move |it| (name, it))
    };
    match names {
        None => members.iter().flat_map(flatten).collect(),
        Some(names) if names.is_empty() => members.iter().flat_map(flatten).collect(),
        Some(names) if names.len() == 1 => names
            .iter()
            .next()
            .and_then(|single| members.get_key_value(single))
            .into_iter()
            .flat_map(flatten)
            .collect(),
        Some(names) => members
            .iter()
            .filter(|(name, _)| names.contains(*name))
            .flat_map(flatten)
            .collect(),
    }
}

pub(super) fn process_associated_items_with_self_subst(
    db: &RoverDb,
    lookup: &ImplLookup<'_>,
    context: &AnyRsElement,
    type_: &Ty,
    ns: Namespaces,
    self_subst: &Substitution,
    processor: &mut dyn RsResolveProcessorBase<AssocItemScopeEntry>,
) -> bool {
    let mut processor = processor.wrap_with_mapper(|it: AssocItemScopeEntry| {
        let subst = &it.subst + self_subst;
        AssocItemScopeEntry { subst, ..it }
    });
    process_associated_items(db, lookup, type_, ns, context, &mut processor)
}
