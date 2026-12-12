//! Regression tests for edition 2024 crates, the edition 2024 standard library and
//! edition 2024 manifests.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_cargo::project::workspace::Edition;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    CargoTomlTestBase, HighlightFlags, RsAnnotatorTestBase, RsMacroExpansionTestBase,
    RsResolveTestBase,
};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn resolve(descriptor: ProjectDescriptor) -> RsResolveTestBase {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(descriptor)
        .edition(Edition::Edition2024)
}

#[test]
fn std_reexport_from_submodule() {
    resolve(ProjectDescriptor::WithActualStdlib).resolve_by_file_tree(
        r#"
    //- main.rs
        fn main() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }                //^ ...thread/functions.rs|...thread/mod.rs
    "#,
    );
}

#[test]
fn std_reexport_in_type_position() {
    resolve(ProjectDescriptor::WithActualStdlib).resolve_by_file_tree(
        r#"
    //- main.rs
        fn parse() -> Result<u32, std::num::ParseIntError> { "1".parse() }
                                        //^ ...num/error.rs
    "#,
    );
}

#[test]
fn hardcoded_std_reexport_from_submodule() {
    resolve(ProjectDescriptor::WithStdlib).resolve_by_file_tree(
        r#"
    //- main.rs
        fn main() {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }                //^ ...thread/functions.rs|...thread/mod.rs
    "#,
    );
}

#[test]
fn use_of_child_module_item_in_non_root_module() {
    resolve(ProjectDescriptor::Default).check_by_code(
        r#"
        mod outer {
            mod inner {
                pub fn foo() {}
                     //X
            }
            pub use inner::foo;
            pub fn bar() { foo(); }
                         //^
        }
    "#,
    );
}

#[test]
fn extern_crate_without_extern_crate_item() {
    resolve(ProjectDescriptor::WithDependency).resolve_by_file_tree(
        r#"
    //- lib.rs
        use dep_lib_target::foo;
                          //^ dep-lib/lib.rs
    //- dep-lib/lib.rs
        pub fn foo() {}
    "#,
    );
}

#[test]
fn rust_2024_prelude() {
    resolve(ProjectDescriptor::WithStdlib).resolve_by_file_tree(
        r#"
    //- main.rs
        fn f(x: impl IntoFuture) {}
                   //^ ...future/into_future.rs
    "#,
    );
}

fn error_annotator(rustc_version: &str) -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&["RsErrorAnnotator"])
        .hooks(engine())
        .edition(Edition::Edition2024)
        .mock_rustc_version(rustc_version)
}

#[test]
fn let_chains_are_stable_in_edition_2024() {
    error_annotator("1.88.0").check_errors(
        r#"
        fn foo(x: Option<i32>) {
            if let Some(_) = x && let Some(_) = x {};
            while let Some(_) = x && true && let Some(_) = x {};
            if (<error descr="`let` expressions in this position are unstable [E0658]">let Some(_) = x</error>) {};
            if (<error descr="`let` expressions in this position are unstable [E0658]">let Some(_) = x</error> && <error descr="`let` expressions in this position are unstable [E0658]">let Some(_) = x</error>) {};
            if <error descr="`let` expressions in this position are unstable [E0658]">let Some(_) = x</error> || <error descr="`let` expressions in this position are unstable [E0658]">let Some(_) = x</error> {};
        }
    "#,
    );
}

#[test]
fn let_chains_are_unstable_before_rust_1_88() {
    error_annotator("1.87.0").check_errors(
        r#"
        fn foo(x: Option<i32>) {
            if <error descr="`let` expressions in this position are unstable [E0658]">let Some(_) = x</error> && <error descr="`let` expressions in this position are unstable [E0658]">let Some(_) = x</error> {};
        }
    "#,
    );
}

#[test]
fn let_chains_are_unstable_before_edition_2024() {
    error_annotator("1.88.0").edition(Edition::Edition2021).check_errors(
        r#"
        fn foo(x: Option<i32>) {
            if <error descr="`let` expressions in this position are unstable [E0658]">let Some(_) = x</error> && <error descr="`let` expressions in this position are unstable [E0658]">let Some(_) = x</error> {};
        }
    "#,
    );
}

#[test]
fn async_fn_in_edition_2024() {
    error_annotator("1.88.0").check_errors(
        r#"
        pub async fn answer() -> u8 { 42 }
    "#,
    );
}

#[test]
fn expr_2021_fragment() {
    RsMacroExpansionTestBase::new().hooks(engine()).do_test(
        r#"
        macro_rules! twice {
            ($e:expr_2021) => { $e * 2 };
        }
        fn f() -> i32 { twice!(1 + 2) }
    "#,
        &[("(1 + 2) * 2", None)],
    );
}

#[test]
fn future_and_into_future_in_rust_2024_prelude() {
    resolve(ProjectDescriptor::WithStdlib).resolve_by_file_tree(
        r#"
    //- main.rs
        fn f(x: impl Future<Output = ()>) {}
                   //^ ...future/future.rs
    "#,
    );
}

#[test]
fn future_is_not_in_rust_2021_prelude() {
    resolve(ProjectDescriptor::WithStdlib)
        .edition(Edition::Edition2021)
        .resolve_by_file_tree(
            r#"
    //- main.rs
        fn f(x: impl Future<Output = ()>) {}
                   //^ unresolved
    "#,
        );
}

#[test]
fn into_future_is_not_in_rust_2021_prelude() {
    resolve(ProjectDescriptor::WithStdlib)
        .edition(Edition::Edition2021)
        .resolve_by_file_tree(
            r#"
    //- main.rs
        fn f(x: impl IntoFuture) {}
                   //^ unresolved
    "#,
        );
}

fn unsafe_annotator(edition: Edition) -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&["RsUnsafeExpressionAnnotator"])
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .edition(edition)
}

#[test]
fn set_var_requires_unsafe_in_edition_2024() {
    unsafe_annotator(Edition::Edition2024).check_errors(
        r#"
        fn main() {
            <error descr="Call to unsafe function requires unsafe function or block [E0133]">std::env::set_var("K", "V")</error>;
            <error descr="Call to unsafe function requires unsafe function or block [E0133]">std::env::remove_var("K")</error>;
        }
    "#,
    );
}

#[test]
fn set_var_is_safe_in_edition_2021() {
    unsafe_annotator(Edition::Edition2021).check_errors(
        r#"
        fn main() {
            std::env::set_var("K", "V");
            std::env::remove_var("K");
        }
    "#,
    );
}

#[test]
fn deprecated_safe_2024_local_function() {
    let code = r#"
        #[rustc_deprecated_safe_2024(audit_that = "...")]
        unsafe fn foo() {}
        struct S;
        impl S {
            #[rustc_deprecated_safe_2024(audit_that = "...")]
            unsafe fn bar(&self) {}
        }
        fn main() {
            foo();
            S.bar();
        }
    "#;
    unsafe_annotator(Edition::Edition2021).check_errors(code);
    unsafe_annotator(Edition::Edition2024).check_errors(
        r#"
        #[rustc_deprecated_safe_2024(audit_that = "...")]
        unsafe fn foo() {}
        struct S;
        impl S {
            #[rustc_deprecated_safe_2024(audit_that = "...")]
            unsafe fn bar(&self) {}
        }
        fn main() {
            <error descr="Call to unsafe function requires unsafe function or block [E0133]">foo()</error>;
            <error descr="Call to unsafe function requires unsafe function or block [E0133]">S.bar()</error>;
        }
    "#,
    );
}

#[test]
fn shared_reference_to_static_mut_in_edition_2024() {
    error_annotator("1.85.0-nightly").check_errors(
        r#"
        #![feature(raw_ref_op)]
        static mut COUNTER: u32 = 0;
        static IMMUTABLE: u32 = 0;
        fn main() {
            unsafe {
                let _ = <error descr="creating a shared reference to mutable static">&COUNTER</error>;
                let _ = <error descr="creating a mutable reference to mutable static">&mut COUNTER</error>;
                let _ = <error descr="creating a shared reference to mutable static">&(COUNTER)</error>;
                let _ = &raw const COUNTER;
                let _ = &raw mut COUNTER;
                let _ = &IMMUTABLE;
                let _ = COUNTER;
            }
        }
    "#,
    );
}

#[test]
fn shared_reference_to_static_mut_in_edition_2021() {
    error_annotator("1.85.0")
        .edition(Edition::Edition2021)
        .check_errors(
            r#"
        static mut COUNTER: u32 = 0;
        fn main() {
            unsafe {
                let _ = &COUNTER;
                let _ = &mut COUNTER;
            }
        }
    "#,
        );
}

fn syntax_errors_annotator(edition: Edition) -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&["RsSyntaxErrorsAnnotator"])
        .hooks(engine())
        .edition(edition)
}

#[test]
fn reserved_guarded_strings_and_prefixes_in_edition_2024() {
    syntax_errors_annotator(Edition::Edition2024).check_errors(
        r###"
        macro_rules! m { ($($t:tt)*) => {}; }
        m!(<error descr="prefix `foo` is unknown">foo</error>#"bar");
        m!(<error descr="invalid string literal: unprefixed guarded string literals are reserved for future use since Rust 2024">#"foo"#</error>);
        m!(<error descr="invalid string literal: unprefixed guarded string literals are reserved for future use since Rust 2024">##"foo"##</error>);
        m!(<error descr="reserved multi-hash token is forbidden">##</error> x);
        m!(# "foo" #);
        m!(r#"foo"# r#foo # x);
        #[derive(Clone)]
        struct S;
    "###,
    );
}

#[test]
fn reserved_guarded_strings_before_edition_2024() {
    syntax_errors_annotator(Edition::Edition2021).check_errors(
        r###"
        macro_rules! m { ($($t:tt)*) => {}; }
        m!(<error descr="prefix `foo` is unknown">foo</error>#bar);
        m!(#"foo"#);
        m!(## x);
    "###,
    );
    syntax_errors_annotator(Edition::Edition2018).check_errors(
        r###"
        macro_rules! m { ($($t:tt)*) => {}; }
        m!(foo#bar);
    "###,
    );
}

#[test]
fn replace_reference_to_static_mut_with_raw_reference() {
    error_annotator("1.85.0-nightly").check_fix_by_text(
        "Replace with `&raw const`",
        r#"
        #![feature(raw_ref_op)]
        static mut COUNTER: u32 = 0;
        fn main() {
            let _ = unsafe { <error descr="creating a shared reference to mutable static">&/*caret*/COUNTER</error> };
        }
    "#,
        r#"
        #![feature(raw_ref_op)]
        static mut COUNTER: u32 = 0;
        fn main() {
            let _ = unsafe { &raw const COUNTER };
        }
    "#,
    );
}

fn cargo_toml_values() -> CargoTomlTestBase {
    CargoTomlTestBase::with_inspection("CargoTomlInvalidValue").hooks(engine())
}

#[test]
fn edition_2024_and_resolver_3_in_cargo_toml() {
    cargo_toml_values().check_by_text(
        r#"
        [package]
        name = "app"
        edition = "2024"
        resolver = "3"

        [workspace]
        resolver = "3"

        [workspace.package]
        edition = "2024"

        [[bin]]
        name = "tool"
        edition = "2021"

        [dependencies]
        edition = "1.0"
    "#,
        HighlightFlags::ERRORS,
    );
}

#[test]
fn unknown_edition_and_resolver_in_cargo_toml() {
    cargo_toml_values().check_by_text(
        r#"
        [package]
        name = "app"
        edition = <error descr="Unknown value of `edition`, expected one of: \"2015\", \"2018\", \"2021\", \"2024\"">"2027"</error>
        resolver = <error descr="Unknown value of `resolver`, expected one of: \"1\", \"2\", \"3\"">"4"</error>

        [workspace]
        resolver = <error descr="Unknown value of `resolver`, expected one of: \"1\", \"2\", \"3\"">3</error>
    "#,
        HighlightFlags::ERRORS,
    );
}

#[test]
fn resolver_value_completion() {
    CargoTomlTestBase::new()
        .hooks(engine())
        .do_single_completion(
            r#"
        [workspace]
        resolver = 3<caret>
    "#,
            r#"
        [workspace]
        resolver = "3<caret>"
    "#,
        );
}

#[test]
fn edition_2024_value_completion() {
    CargoTomlTestBase::new()
        .hooks(engine())
        .do_single_completion(
            r#"
        [package]
        edition = "24<caret>"
    "#,
            r#"
        [package]
        edition = "2024<caret>"
    "#,
        );
}
