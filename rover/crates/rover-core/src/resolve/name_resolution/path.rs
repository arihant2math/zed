//! Resolution of paths: qualified, type-qualified and trait-relative paths.

use super::*;

pub fn process_path_resolve_variants(
    db: &RoverDb,
    lookup: Option<&ImplLookup<'_>>,
    path: &PsiNode<RsPath>,
    is_completion: bool,
    process_assoc_items: bool,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let context = AnyRsElement::from(path.clone());
    match lookup {
        Some(lookup) => {
            let ctx = PathResolutionContext::new(
                lookup.db(),
                context,
                is_completion,
                process_assoc_items,
                Some(lookup.clone()),
            );
            let path_kind = ctx.classify_path(path);
            process_path_resolve_variants_path_resolution_context(db, &ctx, &path_kind, processor)
        }
        None => {
            let ctx =
                PathResolutionContext::new(db, context, is_completion, process_assoc_items, None);
            let path_kind = ctx.classify_path(path);
            process_path_resolve_variants_path_resolution_context(db, &ctx, &path_kind, processor)
        }
    }
}

pub fn process_path_resolve_variants_path_resolution_context(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    path_kind: &RsPathResolveKind,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    match path_kind {
        RsPathResolveKind::UnqualifiedPath { ns } => {
            if process_self_super_crate(db, *ns, ctx, processor) {
                return true;
            }
            process_nested_scopes_upwards_with_ctx(
                db,
                &ctx.context,
                *ns,
                Some(ctx),
                &mut with_ignoring_secondary_c_self(processor),
            )
        }
        RsPathResolveKind::QualifiedPath {
            path,
            ns,
            qualifier,
            parent,
        } => process_qualified_path_resolve_variants(
            db,
            Some(ctx),
            ctx.is_completion,
            *ns,
            qualifier,
            path,
            parent.as_ref(),
            processor,
        ),
        RsPathResolveKind::ExplicitTypeQualifiedPath { ns, type_qual } => {
            process_explicit_type_qualified_path_resolve_variants(
                db, ctx, *ns, type_qual, processor,
            )
        }
        RsPathResolveKind::MacroDollarCrateIdentifier { path } => {
            process_macro_dollar_crate_resolve_variants(db, path, processor)
        }
        RsPathResolveKind::CrateRelativePath {
            ns,
            has_colon_colon,
            ..
        } => {
            if !has_colon_colon && process_self_super_crate(db, *ns, ctx, processor) {
                return true;
            }
            match &ctx.crate_root {
                Some(crate_root) => {
                    process_item_declarations_in_mod(db, crate_root, *ns, processor, true)
                }
                None => false,
            }
        }
        RsPathResolveKind::ExternCratePath => {
            process_extern_prelude_resolve_variants(db, ctx, processor)
        }
        RsPathResolveKind::AssocTypeBindingPath { parent } => {
            process_assoc_type_variants_rs_assoc_type_binding(db, parent, processor)
        }
    }
}

/// Passes only the first entry named `Self`: the innermost `Self` shadows the outer ones.
fn with_ignoring_secondary_c_self<'a, 'p>(
    processor: &'a mut RsResolveProcessor<'p>,
) -> IgnoringSecondaryCSelfProcessor<'a, 'p> {
    IgnoringSecondaryCSelfProcessor {
        original: processor,
        has_self_item: false,
    }
}

struct IgnoringSecondaryCSelfProcessor<'a, 'p> {
    original: &'a mut RsResolveProcessor<'p>,
    has_self_item: bool,
}

impl RsResolveProcessorBase<AnyScopeEntry> for IgnoringSecondaryCSelfProcessor<'_, '_> {
    fn process(&mut self, entry: AnyScopeEntry) -> bool {
        if entry.name() == "Self" {
            if self.has_self_item {
                return false;
            }
            self.has_self_item = true;
        }
        self.original.process(entry)
    }

    fn names(&self) -> Option<&FxHashSet<SmolStr>> {
        self.original.names()
    }
}

fn is_use_speck(parent: Option<&PsiNode<RsNode>>) -> bool {
    parent.is_some_and(|it| it.kind() == SyntaxKind::USE_SPECK)
}

/// ```text
/// foo::bar
/// |    |
/// |    path
/// qualifier
/// ```
///
/// `ctx` is `None` only for macro call paths.
#[allow(clippy::too_many_arguments)]
pub(super) fn process_qualified_path_resolve_variants(
    db: &RoverDb,
    ctx: Option<&PathResolutionContext<'_>>,
    is_completion: bool,
    ns: Namespaces,
    qualifier: &PsiNode<RsPath>,
    path: &PsiNode<RsPath>,
    parent: Option<&PsiNode<RsNode>>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let resolved_qualifier = qualifier
        .reference(db)
        .and_then(|reference| reference.advanced_resolve(db));
    let primitive_type = TyPrimitive::from_path(db, qualifier, false, None);

    let mut prev_scope = FxHashMap::default();

    if let Some(resolved_qualifier) = &resolved_qualifier {
        let result = if primitive_type.is_some() {
            let mut seen = Vec::new();
            let result = {
                let mut shadowing_processor =
                    processor.wrap_with_before_processing_handler(|e: &AnyScopeEntry| {
                        seen.push((SmolStr::new(e.name()), e.namespaces()));
                    });
                process_qualified_path_resolve_variants1(
                    db,
                    ctx,
                    is_completion,
                    ns,
                    qualifier,
                    resolved_qualifier,
                    path,
                    parent,
                    &mut shadowing_processor,
                )
            };
            for (name, namespaces) in seen {
                if processor.accepts_name(&name) {
                    prev_scope.insert(name, namespaces);
                }
            }
            result
        } else {
            process_qualified_path_resolve_variants1(
                db,
                ctx,
                is_completion,
                ns,
                qualifier,
                resolved_qualifier,
                path,
                parent,
                processor,
            )
        };
        if result {
            return true;
        }
    }

    // `ctx` is `None` only for macro call paths, so processing associated members makes no
    // sense then.
    if let (Some(primitive_type), Some(ctx)) = (primitive_type, ctx) {
        let base_ty = primitive_type.to_ty();
        let result = process_with_shadowing(&prev_scope, ns, processor, |shadowing_processor| {
            process_type_qualified_path_resolve_variants(db, ctx, shadowing_processor, ns, &base_ty)
        });
        if result {
            return true;
        }
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn process_qualified_path_resolve_variants1(
    db: &RoverDb,
    ctx: Option<&PathResolutionContext<'_>>,
    is_completion: bool,
    ns: Namespaces,
    qualifier: &PsiNode<RsPath>,
    resolved_qualifier: &BoundElement<AnyRsElement>,
    path: &PsiNode<RsPath>,
    parent: Option<&PsiNode<RsNode>>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let base = &resolved_qualifier.element;
    let subst = &resolved_qualifier.subst;
    let parent_is_use_speck = is_use_speck(parent);

    if parent_is_use_speck && path.path(db).is_none() {
        NameResolutionTestmarks::SELF_IN_GROUP.hit();
        if processor.process_simple("self", TYPES, base.clone()) {
            return true;
        }
    }

    let base_mod = base.cast::<AnyRsMod>();
    if let Some(base_mod) = &base_mod {
        let result = processor.lazy("super", TYPES, || {
            // `super` is allowed only after `self` and `super`, so it is suggested in
            // completion only when it produces a valid path.
            if !is_completion || is_super_chain(db, qualifier) {
                base_mod.super_(db).map(Into::into)
            } else {
                None
            }
        });
        if result {
            return true;
        }

        if ns.contains(MACROS)
            && process_macros(
                db,
                &AnyRsItemsOwner::from(base_mod.clone()),
                processor,
                path,
            )
        {
            return true;
        }

        // Proc macro crates are not allowed to export anything but procedural macros, and
        // all possible macro exports are collected above. However, all items are allowed
        // when resolving inside the proc macro crate itself.
        let containing_crate = match ctx {
            Some(ctx) => ctx.containing_mod().containing_crate(db),
            None => match path.containing_mod(db) {
                Some(containing_mod) => containing_mod.containing_crate(db),
                None => path.containing_crate(db),
            },
        };
        let base_mod_containing_crate = base_mod.containing_crate(db);
        let resolve_between_different_targets = base_mod_containing_crate != containing_crate;
        if resolve_between_different_targets && base_mod_containing_crate.kind().is_proc_macro() {
            return false;
        }
    }

    // `ctx` is `None` only for macro call paths, so processing anything but macros makes no
    // sense then.
    let Some(ctx) = ctx else {
        return false;
    };

    let mut prev_scope = FxHashMap::default();

    // Procedural macro definitions are functions, so they would be added twice (once as
    // macros, and once as items). To avoid this, `MACROS` is excluded from the namespaces.
    let ns_without_macros = ns.difference(MACROS);
    let result1 = process_with_shadowing_and_update_scope(
        &mut prev_scope,
        ns_without_macros,
        processor,
        |it| {
            if parent_is_use_speck
                && let Some(enum_) = base.cast::<PsiNode<RsEnumItem>>()
                && process_enum_variants(db, it, &enum_, &Substitution::empty())
            {
                return true;
            }
            match &base_mod {
                Some(base_mod) => process_item_declarations_in_mod(
                    db,
                    base_mod,
                    ns_without_macros,
                    it,
                    with_private_imports(db, qualifier, base),
                ),
                None => false,
            }
        },
    );
    if result1 {
        return true;
    }

    let base_trait = base.cast::<PsiNode<RsTraitItem>>();
    if let Some(base_trait) = base_trait
        .clone()
        .filter(|_| !parent_is_use_speck && !qualifier.has_cself(db))
    {
        let bound_trait = BoundElement::with_subst(base_trait, subst.clone());
        if process_trait_relative_path(db, &bound_trait, ns, processor) {
            return true;
        }
    } else if let Some(base_decl) = base
        .cast::<AnyRsTypeDeclarationElement>()
        .filter(|_| !parent_is_use_speck)
    {
        // `Foo::<Bar>::baz`
        let lookup = ctx.impl_lookup();
        let base_impl = base.cast::<PsiNode<nodes::RsImplItem>>();
        let raw_base_ty = if qualifier.has_cself(db) {
            if let Some(impl_) = &base_impl {
                // `impl S { fn foo() { Self::bar() } }`
                impl_
                    .type_reference(db)
                    .map_or_else(Ty::unknown, |it| it.raw_type(db))
            } else if let Some(trait_) = &base_trait {
                Ty::new(TyKind::TypeParameter(TyTypeParameter::self_with_item(
                    AnyRsItemElement::from(trait_.clone()),
                )))
            } else {
                // `struct S([u8; Self::LEN]);`: `Self` of a struct, enum or union definition
                base_decl.declared_type(db)
            }
        } else {
            let generic_decl = base.cast::<AnyRsGenericDeclaration>();
            let real_subst = match generic_decl {
                Some(generic_decl) if qualifier.type_argument_list(db).is_none() => {
                    let type_subst = generic_decl
                        .generics(db)
                        .into_iter()
                        .map(|it| {
                            let origin = Ty::new(TyKind::TypeParameter(it.clone()));
                            let var =
                                Ty::new(TyKind::Infer(TyInfer::TyVar(TyVar::new(Some(origin)))));
                            (it, var)
                        })
                        .collect::<FxIndexMap<_, _>>();
                    let const_subst = generic_decl
                        .const_generics(db)
                        .into_iter()
                        .map(|it| {
                            let origin = Const::new(ConstKind::ConstParameter(it.clone()));
                            let var =
                                Const::new(ConstKind::InferVar(CtInferVar::new(Some(origin))));
                            (it, var)
                        })
                        .collect::<FxIndexMap<_, _>>();
                    subst.substitute_in_values(&Substitution::new(
                        type_subst,
                        FxIndexMap::default(),
                        const_subst,
                    ))
                }
                // If the path contains explicit type arguments `Foo::<_, Bar, _>::baz`, all
                // possible type variables are already substituted (with `_`).
                _ => subst.clone(),
            };
            base_decl.declared_type(db).substitute(&real_subst)
        };
        let base_ty = lookup
            .ctx()
            .normalize_associated_types_in(lookup, &raw_base_ty, 0)
            .value;

        // Self-qualified type paths `Self::Item` inside impl items are restricted to resolve
        // only to members of the current impl or of the implemented trait or its parents.
        let restricted_traits = match &base_impl {
            Some(impl_) if ns.contains(TYPES) && qualifier.has_cself(db) => {
                NameResolutionTestmarks::SELF_RELATED_TYPE_SPECIAL_CASE.hit();
                impl_
                    .implemented_trait(db)
                    .map(|it| it.get_flatten_hierarchy(db, None))
            }
            _ => None,
        };

        if process_enum_variants_with_shadowing(db, &base_ty, &mut prev_scope, ns, processor) {
            return true;
        }

        if !ctx.process_assoc_items {
            return false;
        }

        // The restriction only concerns types: values (`Self::new()` in a trait impl, as
        // offered by completion) come from every impl of the type.
        let result2 =
            process_with_shadowing(&prev_scope, ns, processor, |it| match &restricted_traits {
                Some(restricted_traits) => {
                    process_type_as_trait_ufcs_qualified_path_resolve_variants(
                        db,
                        TYPES,
                        &base_ty,
                        restricted_traits,
                        it,
                    ) || ns.contains(VALUES)
                        && process_type_qualified_path_resolve_variants(
                            db,
                            ctx,
                            it,
                            ns.difference(TYPES),
                            &base_ty,
                        )
                }
                None => process_type_qualified_path_resolve_variants(db, ctx, it, ns, &base_ty),
            });
        if result2 {
            return true;
        }
    }
    false
}

fn process_enum_variants_with_shadowing(
    db: &RoverDb,
    base_ty: &Ty,
    prev_scope: &mut FxHashMap<SmolStr, Namespaces>,
    ns: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let TyKind::Adt(adt) = base_ty.kind() else {
        return false;
    };
    let AnyRsStructOrEnumItemElement::EnumItem(item) = &adt.item else {
        return false;
    };
    let subst = adt.type_parameter_values(db);
    process_with_shadowing_and_update_scope(prev_scope, ns, processor, |it| {
        process_enum_variants(db, it, item, &subst)
    })
}

fn process_enum_variants(
    db: &RoverDb,
    processor: &mut RsResolveProcessor<'_>,
    item: &PsiNode<RsEnumItem>,
    subst: &Substitution,
) -> bool {
    let variants = item
        .variants(db)
        .into_iter()
        .map(AnyRsNamedElement::from)
        .collect::<Vec<_>>();
    process_all_with_subst(db, &variants, subst, ENUM_VARIANT_NS, processor)
}

/// `<T as Trait>::Item` or `<T>::Item`.
fn process_explicit_type_qualified_path_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    ns: Namespaces,
    type_qual: &PsiNode<RsTypeQual>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    // Resolving to the original elements fixes completion of associated types in the explicit
    // UFCS form.
    let trait_ = type_qual
        .trait_ref(db)
        .and_then(|it| it.resolve_to_bound_trait(db))
        .map(|it| BoundElement::with_subst(original_or_self(db, &it.element), it.subst));
    let raw_base_ty = type_qual
        .type_reference(db)
        .map_or_else(Ty::unknown, |it| it.raw_type(db));
    match trait_ {
        Some(trait_) => process_type_as_trait_ufcs_qualified_path_resolve_variants(
            db,
            ns,
            &raw_base_ty,
            &[trait_],
            processor,
        ),
        None => {
            let lookup = ctx.impl_lookup();
            let base_ty = lookup
                .ctx()
                .normalize_associated_types_in(lookup, &raw_base_ty, 0)
                .value;
            let mut prev_scope = FxHashMap::default();
            if process_enum_variants_with_shadowing(db, &base_ty, &mut prev_scope, ns, processor) {
                return true;
            }
            process_with_shadowing(&prev_scope, ns, processor, |it| {
                process_type_qualified_path_resolve_variants(db, ctx, it, ns, &base_ty)
            })
        }
    }
}

fn process_self_super_crate(
    db: &RoverDb,
    ns: Namespaces,
    ctx: &PathResolutionContext<'_>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    if ns.contains(TYPES) {
        if processor.lazy("self", TYPES, || Some(ctx.containing_mod().clone().into())) {
            return true;
        }
        if processor.lazy("super", TYPES, || {
            ctx.containing_mod().super_(db).map(Into::into)
        }) {
            return true;
        }
        if let Some(crate_root) = &ctx.crate_root
            && processor.process_simple("crate", TYPES, crate_root.clone())
        {
            return true;
        }
    }
    false
}

fn process_macro_dollar_crate_resolve_variants(
    db: &RoverDb,
    path: &PsiNode<RsPath>,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    processor.lazy(MACRO_DOLLAR_CRATE_IDENTIFIER, TYPES, || {
        path.resolve_dollar_crate_identifier(db)?
            .root_mod(db)
            .map(Into::into)
    })
}

pub trait NameResolutionRsPathExt {
    /// The crate the `$crate` identifier of the path refers to: the crate of the macro the
    /// path is expanded from.
    fn resolve_dollar_crate_identifier(&self, db: &RoverDb) -> Option<CrateRef>;
}

impl NameResolutionRsPathExt for PsiNode<RsPath> {
    fn resolve_dollar_crate_identifier(&self, db: &RoverDb) -> Option<CrateRef> {
        NameResolutionTestmarks::DOLLAR_CRATE_MAGIC_IDENTIFIER.hit();
        let dollar_crate_source = self
            .find_macro_call_from_which_leaf_is_expanded(db)
            .map_or_else(|| self.upcast(), |call| call.psi());
        dollar_crate_source
            .find_macro_call_expanded_from_non_recursive(db)?
            .psi()
            .cast::<RsMacroCall>()?
            .resolve_to_macro_and_get_containing_crate(db)
    }
}

/// The substitution of `Self` with `ty`.
fn self_subst(ty: &Ty) -> Substitution {
    let mut type_subst = FxIndexMap::default();
    type_subst.insert(TyTypeParameter::self_(), ty.clone());
    type_subst.to_type_subst()
}

fn process_type_qualified_path_resolve_variants(
    db: &RoverDb,
    ctx: &PathResolutionContext<'_>,
    processor: &mut RsResolveProcessor<'_>,
    ns: Namespaces,
    base_ty: &Ty,
) -> bool {
    let lookup = ctx.impl_lookup();
    let base_ty_is_type_parameter = matches!(base_ty.kind(), TyKind::TypeParameter(_));
    let mut shadowing_processor = processor.wrap_with_non_null_mapper(|e: AssocItemScopeEntry| {
        if matches!(e.element, AnyRsAbstractable::TypeAlias(_))
            && base_ty_is_type_parameter
            && matches!(e.source, TraitImplSource::ExplicitImpl(_))
        {
            NameResolutionTestmarks::SKIP_ASSOC_TYPE_FROM_IMPL.hit();
            None
        } else {
            Some(AnyScopeEntry::from(e))
        }
    });
    let self_subst = if matches!(base_ty.kind(), TyKind::TraitObject(_)) {
        Substitution::empty()
    } else {
        self_subst(base_ty)
    };
    process_associated_items_with_self_subst(
        db,
        lookup,
        &ctx.context,
        base_ty,
        ns,
        &self_subst,
        &mut shadowing_processor,
    )
}

/// For `Item` in `<T as Trait>::Item;`, processes the members of `Trait`.
fn process_type_as_trait_ufcs_qualified_path_resolve_variants(
    db: &RoverDb,
    ns: Namespaces,
    base_ty: &Ty,
    restricted_traits: &[BoundElement<PsiNode<RsTraitItem>>],
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let self_subst = self_subst(base_ty);
    for bound_trait in restricted_traits {
        let source = TraitImplSource::Trait(bound_trait.element.clone());
        let subst = &bound_trait.subst + &self_subst;
        if process_trait_members(
            db,
            &bound_trait.element,
            ns,
            &subst,
            base_ty,
            &source,
            processor,
        ) {
            return true;
        }
    }
    false
}

/// `TraitName::foo`.
fn process_trait_relative_path(
    db: &RoverDb,
    base_bound_trait: &BoundElement<PsiNode<RsTraitItem>>,
    ns: Namespaces,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    for bound_trait in base_bound_trait.get_flatten_hierarchy(db, None) {
        let source = TraitImplSource::Trait(bound_trait.element.clone());
        if process_trait_members(
            db,
            &bound_trait.element,
            ns,
            &bound_trait.subst,
            &Ty::unknown(),
            &source,
            processor,
        ) {
            return true;
        }
    }
    false
}

fn process_trait_members(
    db: &RoverDb,
    trait_: &PsiNode<RsTraitItem>,
    ns: Namespaces,
    subst: &Substitution,
    self_ty: &Ty,
    source: &TraitImplSource,
    processor: &mut RsResolveProcessor<'_>,
) -> bool {
    let Some(ns_filter) = assoc_members_ns_filter(ns) else {
        return false;
    };
    let members = trait_
        .members(db)
        .map(|it| it.expanded_members(db))
        .unwrap_or_default();
    for item in members {
        if !ns_filter(&item) {
            continue;
        }
        let Some(name) = item.name(db) else {
            continue;
        };
        let namespaces = assoc_member_namespaces(&item);
        let entry = AssocItemScopeEntry::new(
            name,
            item,
            namespaces,
            subst.clone(),
            self_ty.clone(),
            source.clone(),
        );
        if processor.process(entry.into()) {
            return true;
        }
    }
    false
}
