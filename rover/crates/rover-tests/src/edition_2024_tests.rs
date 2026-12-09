//! Regression tests for edition 2024 crates and the edition 2024 standard library.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_cargo::project::workspace::Edition;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    RsAnnotatorTestBase, RsMacroExpansionTestBase, RsResolveTestBase,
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
