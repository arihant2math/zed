//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/ext/RsPsiStructureTest.kt

use rover_core::presentation::presentation_info::PresentationInfoExt;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::*;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsConstant, RsExternCrateItem, RsFunction, RsImplItem, RsTypeAlias,
};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// `checkElement<E>(code) { callback }`: `callback` on the first `E` of the non-physical file
/// `main.rs` with the text `code`.
fn check_element<E: AstNode>(
    ctx: &MethodContext<'_>,
    code: &str,
    callback: impl Fn(&RoverDb, PsiNode<E>),
) {
    ctx.run(|fixture| {
        let file = RsPsiFactory::new().create_file(code);
        let db = fixture.db();
        let element = file
            .syntax_node(db)
            .syntax()
            .descendants()
            .skip(1)
            .find_map(E::cast)
            .unwrap_or_else(|| panic!("No {} in\n{code}", std::any::type_name::<E>()));
        callback(db, PsiNode::new(element));
    });
}

fn check_owner<E: AstNode>(
    ctx: &MethodContext<'_>,
    cond: fn(&RsAbstractableOwner) -> bool,
    code: &str,
) where
    PsiNode<E>: RsAbstractable,
{
    check_element::<E>(ctx, code, |db, it| assert!(cond(&it.owner(db))));
}

fn is_free(owner: &RsAbstractableOwner) -> bool {
    matches!(owner, RsAbstractableOwner::Free)
}

fn is_foreign(owner: &RsAbstractableOwner) -> bool {
    matches!(owner, RsAbstractableOwner::Foreign)
}

fn is_trait(owner: &RsAbstractableOwner) -> bool {
    matches!(owner, RsAbstractableOwner::Trait(_))
}

fn is_impl(owner: &RsAbstractableOwner) -> bool {
    matches!(owner, RsAbstractableOwner::Impl { .. })
}

fn test_function_role_free(ctx: &MethodContext<'_>) {
    check_owner::<RsFunction>(ctx, is_free, "fn main() {}");
}

fn test_function_role_foreign(ctx: &MethodContext<'_>) {
    check_owner::<RsFunction>(ctx, is_foreign, "extern { fn foo(); }");
}

fn test_function_role_trait_method(ctx: &MethodContext<'_>) {
    check_owner::<RsFunction>(ctx, is_trait, "trait S { fn foo() {} }");
}

fn test_function_role_inherent_impl_method(ctx: &MethodContext<'_>) {
    check_owner::<RsFunction>(
        ctx,
        |it| is_impl(it) && it.is_inherent_impl(),
        "impl S { fn foo() {} }",
    );
}

fn test_function_role_trait_impl_method(ctx: &MethodContext<'_>) {
    check_owner::<RsFunction>(
        ctx,
        |it| is_impl(it) && it.is_trait_impl(),
        "impl S for T { fn foo() {} }",
    );
}

fn test_type_alias_role_free_1(ctx: &MethodContext<'_>) {
    check_owner::<RsTypeAlias>(ctx, is_free, "type T = ();");
}

fn test_type_alias_role_free_2(ctx: &MethodContext<'_>) {
    check_owner::<RsTypeAlias>(ctx, is_free, "fn main() { type T = (); }");
}

fn test_type_alias_role_impl_method(ctx: &MethodContext<'_>) {
    check_owner::<RsTypeAlias>(ctx, is_impl, "impl S for X { type T = (); }");
}

fn test_type_alias_role_trait_method(ctx: &MethodContext<'_>) {
    check_owner::<RsTypeAlias>(ctx, is_trait, "trait S { type T; }");
}

fn test_constant_role_free_1(ctx: &MethodContext<'_>) {
    check_owner::<RsConstant>(ctx, is_free, "const C: () = ();");
}

fn test_constant_role_free_2(ctx: &MethodContext<'_>) {
    check_owner::<RsConstant>(ctx, is_free, "fn main() { const C: () = (); }");
}

fn test_constant_role_foreign(ctx: &MethodContext<'_>) {
    check_owner::<RsConstant>(ctx, is_foreign, "extern { static C: (); }");
}

fn test_constant_role_impl_method(ctx: &MethodContext<'_>) {
    check_owner::<RsConstant>(ctx, is_impl, "impl S for X { const C: () = (); }");
}

fn test_constant_role_trait_method(ctx: &MethodContext<'_>) {
    check_owner::<RsConstant>(ctx, is_trait, "trait S { const C: () = (); }");
}

fn test_trait_implementation_info(ctx: &MethodContext<'_>) {
    check_element::<RsImplItem>(
        ctx,
        r#"
        trait T {
            fn optional_fn() { }
            fn required_fn();
            fn another_required_fn();
            type RequiredType;
            type same_name;
            const same_name: i32;
        }

        struct S;

        impl T for S {
            fn another_required_fn() { }
            type same_name = ();
        }
    "#,
        |db, impl_| {
            let trait_ = impl_
                .trait_ref(db)
                .and_then(|it| it.resolve_to_trait(db))
                .expect("the trait of the impl");
            let impl_info =
                TraitImplementationInfo::create(db, &trait_, &impl_).expect("the impl info");
            let names = |members: &[AnyRsAbstractable]| -> Vec<String> {
                members
                    .iter()
                    .map(|it| it.name(db).unwrap_or_default().to_string())
                    .collect()
            };
            assert_eq!(
                names(&impl_info.declared),
                [
                    "optional_fn",
                    "required_fn",
                    "another_required_fn",
                    "RequiredType",
                    "same_name",
                    "same_name"
                ]
            );
            assert_eq!(
                names(&impl_info.missing_implementations),
                ["required_fn", "RequiredType", "same_name"]
            );
        },
    );
}

fn test_extern_crate_presentation_info(ctx: &MethodContext<'_>) {
    check_element::<RsExternCrateItem>(
        ctx,
        r#"
        #[macro_use]
        #[macro_reexport(vec, format)]
        extern crate collections as core_collections;
    "#,
        |db, it| {
            let info = it
                .presentation_info(db)
                .expect("presentation info")
                .signature_text;
            assert_eq!(info, "extern crate <b>collections</b>");
        },
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsPsiStructureTest",
        [
            test_function_role_free,
            test_function_role_foreign,
            test_function_role_trait_method,
            test_function_role_inherent_impl_method,
            test_function_role_trait_impl_method,
            test_type_alias_role_free_1,
            test_type_alias_role_free_2,
            test_type_alias_role_impl_method,
            test_type_alias_role_trait_method,
            test_constant_role_free_1,
            test_constant_role_free_2,
            test_constant_role_foreign,
            test_constant_role_impl_method,
            test_constant_role_trait_method,
            test_trait_implementation_info,
            test_extern_crate_presentation_info
        ]
    );
}
