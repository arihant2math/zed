//! Regression tests for precise capturing (`impl Trait + use<'a, T>`) and the edition 2024
//! lifetime capture rules of return position `impl Trait`.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_cargo::project::workspace::Edition;
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::ext::{RsNamedElement, RsTraitTypeCapturesExt, RsTraitTypeExt};
use rover_core::psi::rs_file::RsFile;
use rover_syntax::generated::nodes::RsTraitType;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::fixture::{RsTestBase, TestFixture};
use rover_test_harness::harness::{
    HighlightFlags, RsAnnotatorTestBase, RsInspectionsTestBase, RsResolveTestBase, check_by_text,
};
use rover_test_harness::hooks::{RefactoringRequest, expect_hook};
use rover_test_harness::util::trim_indent;
use smol_str::SmolStr;

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn resolve() -> RsResolveTestBase {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::Default)
        .edition(Edition::Edition2024)
}

#[test]
fn lifetime_in_use_bound_of_free_function() {
    resolve().check_by_code(
        r#"
        fn process<'a, T>(x: &'a T)
                 //X
            -> impl Iterator<Item = &'a T> + use<'a, T> {
                                                //^
            std::iter::once(x)
        }
    "#,
    );
}

#[test]
fn type_parameter_in_use_bound_of_free_function() {
    resolve().check_by_code(
        r#"
        fn process<'a, T>(x: &'a T)
                     //X
            -> impl Sized + use<'a, T> { x }
                                  //^
    "#,
    );
}

#[test]
fn const_parameter_in_use_bound() {
    resolve().check_by_code(
        r#"
        fn f<const N: usize>()
                 //X
            -> impl Sized + use<N> { [0; N] }
                              //^
    "#,
    );
}

#[test]
fn self_in_use_bound_of_trait_method() {
    resolve().check_by_code(
        r#"
        trait Service {
            //X
            fn handle<'a>(&self, req: &'a str) -> impl Sized + use<'_, Self>;
                                                                     //^
        }
    "#,
    );
}

#[test]
fn lifetime_of_impl_in_use_bound_of_method() {
    resolve().check_by_code(
        r#"
        struct S<'a>(&'a u8);
        impl<'a> S<'a> {
           //X
            fn f<T>(&self, t: T) -> impl Sized + use<'a, T> { t }
        }                                          //^
    "#,
    );
}

#[test]
fn type_parameter_of_trait_in_use_bound() {
    resolve().check_by_code(
        r#"
        trait Tr<T> {
               //X
            fn f(&self) -> impl Sized + use<T, Self>;
        }                                 //^
    "#,
    );
}

#[test]
fn unknown_parameter_in_use_bound_is_unresolved() {
    resolve().check_by_code(
        r#"
        fn f<T>() -> impl Sized + use<U> {}
                                    //^ unresolved
    "#,
    );
}

fn error_annotator() -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&["RsErrorAnnotator"])
        .hooks(engine())
        .edition(Edition::Edition2024)
}

#[test]
fn no_errors_on_use_bounds() {
    error_annotator().check_errors(
        r#"
        use std::fmt::Debug;
        fn empty() -> impl Sized + use<> {}
        fn process<'a, T>(x: &'a T) -> impl Iterator<Item = &'a T> + use<'a, T> {
            std::iter::once(x)
        }
        fn first<'a>(x: &'a u8) -> impl use<'a> + Debug { x }
        fn konst<const N: usize>() -> impl Sized + use<N,> { [0u8; N] }
        trait Service {
            fn handle<'a>(&self, req: &'a str) -> impl Sized + use<'_, Self>;
            fn by_ref(&self) -> impl Iterator<Item = u8> + use<Self>;
        }
        struct S<'s>(&'s u8);
        impl<'s> S<'s> {
            fn f<'a, T>(&'a self, t: T) -> impl Sized + use<'a, 's, T> { t }
            fn g(&self) -> impl Debug + use<'_, 's> { self.0 }
        }
    "#,
    );
}

#[test]
fn undeclared_lifetime_in_use_bound() {
    error_annotator().check_errors(
        r#"
        fn f<'a>(x: &'a u8) -> impl Sized + use<'a, <error descr="Use of undeclared lifetime name `'b` [E0261]">'b</error>> { x }
    "#,
    );
}

#[test]
fn no_missing_assoc_type_error_on_use_bound() {
    RsInspectionsTestBase::with_inspection("RsWrongAssocTypeArgumentsInspection")
        .hooks(engine())
        .edition(Edition::Edition2024)
        .check_by_text(
            r#"
        trait Tr { type Item; }
        trait Service { fn f(&self) -> impl Tr<Item = u8> + use<Self>; }
        fn g<T: Tr>(t: T) -> impl Tr<Item = u8> + use<T> { loop {} }
    "#,
        );
}

fn check_rename(new_name: &str, before: &str, after: &str) {
    let before = trim_indent(before);
    let after = trim_indent(after);
    RsTestBase::new()
        .hooks(engine())
        .edition(Edition::Edition2024)
        .run(|fixture| {
            check_by_text(fixture, &before, &after, "main.rs", |fixture| {
                rename_element_at_caret(fixture, new_name);
            });
        });
}

fn rename_element_at_caret(fixture: &mut TestFixture, new_name: &str) {
    let hooks = fixture.hooks().clone();
    let request = RefactoringRequest {
        kind: SmolStr::new("rename"),
        options: serde_json::json!({
            "new_name": new_name,
            "search_in_comments": false,
        }),
    };
    fixture.with_editor(|db, editor| expect_hook(hooks.refactor(db, editor, &request)));
}

#[test]
fn rename_lifetime_used_in_use_bound() {
    check_rename(
        "'b",
        r#"
        fn f<'a/*caret*/>(x: &'a u8) -> impl Sized + use<'a> { x }
    "#,
        r#"
        fn f<'b>(x: &'b u8) -> impl Sized + use<'b> { x }
    "#,
    );
}

#[test]
fn rename_lifetime_from_use_bound() {
    check_rename(
        "'b",
        r#"
        trait Tr {
            fn f<'a>(&self, x: &'a u8) -> impl Sized + use<'a/*caret*/, Self>;
        }
    "#,
        r#"
        trait Tr {
            fn f<'b>(&self, x: &'b u8) -> impl Sized + use<'b, Self>;
        }
    "#,
    );
}

#[test]
fn rename_type_parameter_used_in_use_bound() {
    check_rename(
        "U",
        r#"
        struct S;
        impl S {
            fn f<T/*caret*/>(&self, t: T) -> impl Sized + use<'_, T> { t }
        }
    "#,
        r#"
        struct S;
        impl S {
            fn f<U>(&self, t: U) -> impl Sized + use<'_, U> { t }
        }
    "#,
    );
}

#[test]
fn find_usages_of_type_parameter_include_use_bound() {
    RsTestBase::new()
        .hooks(engine())
        .edition(Edition::Edition2024)
        .run(|fixture| {
            fixture.configure_by_text_named(
                "main.rs",
                "fn f<<caret>T>(t: T) -> impl Sized + use<T> { t }",
            );
            let offset = fixture.caret_offset();
            let usages = expect_hook(fixture.hooks().find_usages(
                fixture.db(),
                fixture.file_id(),
                offset,
                None,
            ));
            assert_eq!(usages.len(), 2, "{usages:?}");
        });
}

#[test]
fn errors_on_invalid_use_bounds() {
    error_annotator().check_errors(
        r#"
        trait Tr {}
        fn apit(x: impl Sized + <error descr="`use<...>` precise capturing syntax not allowed in argument-position `impl Trait`">use<></error>) {}
        fn dyn_bound(x: &(dyn Tr + <error descr="`use<...>` precise capturing syntax not allowed in `dyn` trait object bounds">use<></error>)) {}
        fn type_bound<T: Sized + <error descr="`use<...>` precise capturing syntax not allowed in bounds">use<></error>>() {}
        trait Sup: Sized + <error descr="`use<...>` precise capturing syntax not allowed in supertrait lists">use<></error> {}
        fn duplicate<'a>(x: &'a u8) -> impl Sized + use<'a> + <error descr="duplicate `use<...>` precise capturing syntax">use<'a></error> { x }
        fn order<'a, T>(x: &'a T) -> impl Sized + use<T, <error descr="lifetime parameter `'a` must be listed before non-lifetime parameters">'a</error>> { x }
        fn twice<T>(x: T) -> impl Sized + use<T, <error descr="cannot capture parameter `T` twice">T</error>> { x }
        fn missing_type<T>(x: T) -> impl Sized + <error descr="`impl Trait` must mention all type parameters in scope in `use<...>`">use<></error> {}
        fn missing_const<const N: usize>() -> impl Sized + <error descr="`impl Trait` must mention all const parameters in scope in `use<...>`">use<></error> {}
        fn with_apit(x: impl Sized) -> impl Sized + <error descr="`impl Trait` must mention all type parameters in scope in `use<...>`">use<></error> {}
        fn bound_lifetime<'a>(x: &'a u8) -> impl Sized + <error descr="`impl Trait` captures lifetime parameter, but it is not mentioned in `use<...>` precise captures list">'a</error> + use<> { x }
        struct S<T>(T);
        impl<T> S<T> {
            fn alias(&self) -> impl Sized + use<<error descr="`Self` can't be captured in `use<...>` precise captures list, since it is an alias">Self</error>, T> {}
            fn missing_impl_type(&self) -> impl Sized + <error descr="`impl Trait` must mention all type parameters in scope in `use<...>`">use<'_></error> {}
        }
        trait Service<'t> {
            fn no_self(&self) -> impl Sized + <error descr="`impl Trait` must mention the `Self` type of the trait in `use<...>`">use<'t></error>;
            fn no_trait_lifetime(&self) -> impl Sized + <error descr="`impl Trait` captures lifetime parameter, but it is not mentioned in `use<...>` precise captures list">use<Self></error>;
            fn method_lifetime_is_optional<'a>(&self, x: &'a u8) -> impl Sized + use<'t, Self>;
        }
    "#,
    );
}

#[test]
fn precise_capturing_is_experimental_before_rust_1_82() {
    error_annotator().mock_rustc_version("1.81.0").check_errors(
        r#"
        fn f<'a>(x: &'a u8) -> impl Sized + <error descr="precise captures on `impl Trait` are experimental [E0658]">use<'a></error> { x }
    "#,
    );
}

#[test]
fn precise_capturing_in_traits_is_experimental_before_rust_1_87() {
    error_annotator().mock_rustc_version("1.86.0-nightly").check_errors(
        r#"
        #![feature(return_position_impl_trait_in_trait)]
        fn f<'a>(x: &'a u8) -> impl Sized + use<'a> { x }
        trait Tr {
            fn f(&self) -> impl Sized + <error descr="`use<...>` precise capturing syntax is currently not allowed in return-position `impl Trait` in traits [E0658]">use<Self></error>;
        }
        impl Tr for () {
            fn f(&self) -> impl Sized + <error descr="`use<...>` precise capturing syntax is currently not allowed in return-position `impl Trait` in traits [E0658]">use<></error> {}
        }
    "#,
    );
}

#[test]
fn precise_capturing_in_traits_is_stable_since_rust_1_87() {
    error_annotator()
        .mock_rustc_version("1.87.0-nightly")
        .check_errors(
            r#"
        #![feature(return_position_impl_trait_in_trait)]
        trait Tr {
            fn f(&self) -> impl Sized + use<Self>;
        }
        impl Tr for () {
            fn f(&self) -> impl Sized + use<> {}
        }
    "#,
        );
}

#[test]
fn no_unresolved_references_in_use_bounds() {
    RsInspectionsTestBase::with_inspection("RsUnresolvedReferenceInspection")
        .hooks(engine())
        .edition(Edition::Edition2024)
        .check_by_text(
            r#"
        trait Bound {}
        fn f<'a, T, const N: usize>(x: &'a T) -> impl Bound + use<'a, T, N> { loop {} }
        trait Tr<U> { fn g(&self) -> impl Bound + use<U, Self>; }
        fn h() -> impl Bound + use<<error descr="Unresolved reference: `X`">X</error>> {}
    "#,
        );
}

#[test]
fn elide_lifetimes_in_use_bound() {
    RsInspectionsTestBase::with_inspection("RsNeedlessLifetimesInspection")
        .hooks(engine())
        .edition(Edition::Edition2024)
        .check_fix_by_text_with(
            "Elide lifetimes",
            r#"
        <weak_warning descr="Explicit lifetimes given in parameter types where they could be elided">fn /*caret*/foo<'a, T>(x: &'a T) -> impl Sized + use<'a, T></weak_warning> { x }
    "#,
            r#"
        fn foo<T>(x: &T) -> impl Sized + use<'_, T> { x }
    "#,
            HighlightFlags {
                check_weak_warn: true,
                ..HighlightFlags::default()
            },
        );
}

/// The names of the lifetime parameters captured by each `impl Trait` of `code`, `None` for
/// the ones that are not in return position.
fn captured_lifetimes(edition: Edition, code: &str) -> Vec<Option<Vec<String>>> {
    let code = trim_indent(code);
    let result = std::sync::Mutex::new(Vec::new());
    RsTestBase::new()
        .hooks(engine())
        .edition(edition)
        .run(|fixture| {
            let file_id = fixture.configure_by_text_named("main.rs", &code);
            let db = fixture.db();
            let file = RsFile::from_file_id(db, file_id).expect("a Rust file");
            let captured = file
                .descendants_of_type::<PsiNode<RsTraitType>>(db)
                .into_iter()
                .filter(|it| it.is_impl(db))
                .map(|it| {
                    it.captured_lifetime_parameters(db).map(|parameters| {
                        parameters
                            .iter()
                            .map(|it| it.name(db).unwrap_or_default().to_string())
                            .collect()
                    })
                })
                .collect();
            *result.lock().unwrap() = captured;
        });
    result.into_inner().unwrap()
}

const CAPTURES: &str = r#"
    struct S<'s>(&'s u8);
    impl<'s> S<'s> {
        fn bounds<'a, 'b>(&self, x: &'a u8, y: &'b u8) -> impl Sized + 'a { x }
        fn precise<'a, 'b>(&self, x: &'a u8, y: &'b u8) -> impl Sized + use<'b> { y }
    }
    trait Tr<'t> { fn in_trait<'a>(&self, x: &'a u8) -> impl Sized; }
    fn nested<'a>(x: &'a u8) -> Option<impl Sized> { None }
    fn argument(x: impl Sized) {}
"#;

fn names(names: &[&str]) -> Option<Vec<String>> {
    Some(names.iter().map(|it| it.to_string()).collect())
}

#[test]
fn rpit_captures_lifetimes_mentioned_in_bounds_before_edition_2024() {
    assert_eq!(
        captured_lifetimes(Edition::Edition2021, CAPTURES),
        vec![
            names(&["'a"]),
            names(&["'b"]),
            names(&["'t", "'a"]),
            names(&[]),
            None,
        ]
    );
}

#[test]
fn rpit_captures_all_lifetimes_in_scope_in_edition_2024() {
    assert_eq!(
        captured_lifetimes(Edition::Edition2024, CAPTURES),
        vec![
            names(&["'s", "'a", "'b"]),
            names(&["'b"]),
            names(&["'t", "'a"]),
            names(&["'a"]),
            None,
        ]
    );
}

#[test]
fn format_use_bounds() {
    let before = trim_indent(
        r#"
        fn f<'a, T>(x: &'a T) -> impl Sized+use <'a,T> { x }
        trait Tr { fn g(&self) -> impl Sized  +  use< '_ , Self >; }
    "#,
    );
    let after = trim_indent(
        r#"
        fn f<'a, T>(x: &'a T) -> impl Sized + use<'a, T> { x }

        trait Tr { fn g(&self) -> impl Sized + use<'_, Self>; }
    "#,
    );
    RsTestBase::new()
        .hooks(engine())
        .edition(Edition::Edition2024)
        .run(|fixture| {
            fixture.inline_main(&before);
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.reformat(db, editor, None)));
            fixture.check_result(&after);
        });
}
