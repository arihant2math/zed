//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/type/RsPrimitiveTypeImplsTest.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::*;
use rover_core::resolve::impl_lookup::ImplLookup;
use rover_core::types::trait_ref::TraitRef;
use rover_core::types::ty::{Ty, TyFloat, TyInteger};
use rover_syntax::generated::nodes::{RsTraitItem, RsTypeParamBounds};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

use crate::psi_util::find_element_in_editor;

fn integers() -> impl Iterator<Item = Ty> {
    TyInteger::VALUES.into_iter().map(Ty::integer)
}

fn floats() -> impl Iterator<Item = Ty> {
    TyFloat::VALUES.into_iter().map(Ty::float)
}

fn do_test(ctx: &MethodContext<'_>, primitive_types: Vec<Ty>, trait_: &str) {
    ctx.run(|fixture| {
        fixture.inline_file(
            &format!(
                "
            fn foo<T: {trait_}>(x: T) {{}}
                    //^
        "
            ),
            "main.rs",
        );
        let db = fixture.db();
        let type_bounds = find_element_in_editor::<RsTypeParamBounds>(fixture);
        let trait_items: Vec<PsiNode<RsTraitItem>> = type_bounds
            .polybound_list(db)
            .into_iter()
            .map(|it| {
                it.bound(db)
                    .and_then(|it| it.trait_ref(db))
                    .and_then(|it| it.path(db))
                    .and_then(|it| it.reference(db)?.resolve(db))
                    .and_then(|it| it.cast::<PsiNode<RsTraitItem>>())
                    .expect("Can't find type bounds")
            })
            .collect();
        let lookup = ImplLookup::relative_to(db, &type_bounds);
        for ty in &primitive_types {
            for trait_item in &trait_items {
                let trait_ref = TraitRef {
                    self_ty: ty.clone(),
                    trait_: trait_item.with_subst(db, std::slice::from_ref(ty)),
                };
                assert!(
                    lookup.can_select(&trait_ref, 0),
                    "`{ty:?}` should implement `{}` trait",
                    trait_item.name(db).unwrap_or_default()
                );
            }
        }
    });
}

fn test_sized_types(ctx: &MethodContext<'_>) {
    let types = integers()
        .chain(floats())
        .chain([Ty::bool(), Ty::char(), Ty::unit()])
        .collect();
    do_test(ctx, types, "Sized");
}

fn test_clone_types(ctx: &MethodContext<'_>) {
    let types = integers()
        .chain(floats())
        .chain([Ty::bool(), Ty::char(), Ty::unit()])
        .collect();
    do_test(ctx, types, "Clone");
}

fn test_copy_types(ctx: &MethodContext<'_>) {
    let types = integers()
        .chain(floats())
        .chain([Ty::bool(), Ty::char(), Ty::unit()])
        .collect();
    do_test(ctx, types, "Copy");
}

fn test_default_types(ctx: &MethodContext<'_>) {
    let types = integers()
        .chain(floats())
        .chain([Ty::bool(), Ty::char(), Ty::unit()])
        .collect();
    do_test(ctx, types, "Default");
}

fn test_debug_types(ctx: &MethodContext<'_>) {
    let types = integers()
        .chain(floats())
        .chain([Ty::bool(), Ty::char(), Ty::unit(), Ty::str()])
        .collect();
    do_test(ctx, types, "std::fmt::Debug");
}

fn test_partialeq_types(ctx: &MethodContext<'_>) {
    let types = integers()
        .chain(floats())
        .chain([Ty::bool(), Ty::char(), Ty::unit(), Ty::str()])
        .collect();
    do_test(ctx, types, "PartialEq");
}

fn test_eq_types(ctx: &MethodContext<'_>) {
    let types = integers()
        .chain([Ty::bool(), Ty::char(), Ty::unit(), Ty::str()])
        .collect();
    do_test(ctx, types, "Eq");
}

fn test_partialord_types(ctx: &MethodContext<'_>) {
    let types = integers()
        .chain(floats())
        .chain([Ty::bool(), Ty::char(), Ty::unit(), Ty::str()])
        .collect();
    do_test(ctx, types, "PartialOrd");
}

fn test_ord_types(ctx: &MethodContext<'_>) {
    let types = integers()
        .chain([Ty::bool(), Ty::char(), Ty::unit(), Ty::str()])
        .collect();
    do_test(ctx, types, "Ord");
}

fn test_hash_types(ctx: &MethodContext<'_>) {
    let types = integers()
        .chain([Ty::bool(), Ty::char(), Ty::str()])
        .collect();
    do_test(ctx, types, "std::hash::Hash");
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsPrimitiveTypeImplsTest",
        [
            test_sized_types,
            test_clone_types,
            test_copy_types,
            test_default_types,
            test_debug_types,
            test_partialeq_types,
            test_eq_types,
            test_partialord_types,
            test_ord_types,
            test_hash_types
        ]
    );
}
