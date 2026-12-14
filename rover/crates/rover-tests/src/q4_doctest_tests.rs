//! Regression tests for doctests that rustdoc compiles but were reported with errors: hidden
//! `include!` lines of a shared setup file and doc comments inside `macro_rules!` bodies.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{HighlightFlags, RsAnnotatorTestBase, RsResolveTestBase};

use crate::engine::RoverEngine;

fn resolve() -> RsResolveTestBase {
    set_unit_test_mode(true);
    RsResolveTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithDependency)
}

fn check_doctest_injections(code: &str) {
    set_unit_test_mode(true);
    RsAnnotatorTestBase::with_annotators(&["RsDoctestAnnotator"])
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithDependency)
        .check_by_file_tree(
            &format!("//- lib.rs\n/*caret*/{code}"),
            HighlightFlags {
                check_warn: false,
                check_info: true,
                check_weak_warn: false,
                ignore_extra_highlighting: false,
            },
            true,
        );
}

#[test]
fn hidden_include_brings_setup_items_into_scope() {
    resolve().resolve_by_file_tree(
        r#"
    //- lib.rs
        /// ```
        /// # include!("doctest_setup.rs");
        /// # fn main() {
        /// let conn = establish_connection();
        ///            //^ ...lib.rs
        /// # }
        /// ```
        pub fn foo() {}
    //- doctest_setup.rs
        fn establish_connection() -> u32 { 0 }
    "#,
    );
}

#[test]
fn hidden_include_brings_setup_imports_into_scope() {
    resolve().resolve_by_file_tree(
        r#"
    //- lib.rs
        /// ```
        /// # include!("doctest_setup.rs");
        /// # fn main() {
        /// bar();
        /// //^ lib.rs
        /// # }
        /// ```
        pub fn foo() {}
        pub fn bar() {}
    //- doctest_setup.rs
        use test_package::bar;
    "#,
    );
}

#[test]
fn include_path_is_relative_to_documented_file() {
    resolve().resolve_by_file_tree(
        r#"
    //- lib.rs
        pub mod a;
    //- a/mod.rs
        /// ```
        /// # include!("../doctest_setup.rs");
        /// # fn main() {
        /// let conn = establish_connection();
        ///            //^ ...mod.rs
        /// # }
        /// ```
        pub fn foo() {}
    //- doctest_setup.rs
        fn establish_connection() -> u32 { 0 }
    "#,
    );
}

#[test]
fn nested_include_is_relative_to_included_file() {
    resolve().resolve_by_file_tree(
        r#"
    //- lib.rs
        /// ```
        /// # include!("setup/upsert.rs");
        /// # fn main() {
        /// let conn = establish_connection();
        ///            //^ ...lib.rs
        /// let user = User;
        /// # }
        /// ```
        pub fn foo() {}
    //- setup/upsert.rs
        include!("../doctest_setup.rs");
        struct User;
    //- doctest_setup.rs
        fn establish_connection() -> u32 { 0 }
    "#,
    );
}

#[test]
fn include_without_main_is_expanded_into_generated_main() {
    resolve().resolve_by_file_tree(
        r#"
    //- lib.rs
        /// ```
        /// # include!("doctest_setup.rs");
        /// let conn = establish_connection();
        ///            //^ ...lib.rs
        /// ```
        pub fn foo() {}
    //- doctest_setup.rs
        fn establish_connection() -> u32 { 0 }
    "#,
    );
}

#[test]
fn include_of_missing_file_stays_unresolved() {
    resolve().resolve_by_file_tree(
        r#"
    //- lib.rs
        /// ```
        /// # include!("missing.rs");
        /// # fn main() {
        /// let conn = establish_connection();
        ///            //^ unresolved
        /// # }
        /// ```
        pub fn foo() {}
    "#,
    );
}

#[test]
fn include_line_is_not_an_injected_fragment() {
    check_doctest_injections(
        r#"/// ```
///<info> # include!("doctest_setup.rs");
</info>///<info> <inject>let a = 0;
</inject></info>/// ```
fn foo() {}
//- doctest_setup.rs
fn establish_connection() -> u32 { 0 }
"#,
    );
}

#[test]
fn doc_comments_in_macro_rules_body_are_not_doctests() {
    check_doctest_injections(
        r#"/// ```
///<info> <inject>let a = 0;
</inject></info>/// ```
macro_rules! must_use {
    ($($name:ident #[$expr:meta])*) => {$(
        /// ```
        /// let v: Vec<u32> = (0..3).collect();
        /// let _ =
        #[$expr]
        /// ```
        ///
        /// Now trigger the lint.
        ///
        /// ```compile_fail
        /// #![deny(unused_must_use)]
        #[$expr]
        /// ```
        pub mod $name {}
    )*}
}
"#,
    );
}

#[test]
fn doc_comments_in_macro_2_body_are_not_doctests() {
    check_doctest_injections(
        r#"pub macro foo($name:ident) {
    /// ```
    /// Now trigger the lint.
    /// ```
    pub fn $name() {}
}
"#,
    );
}
