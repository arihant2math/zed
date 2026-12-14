//! Regression tests for built-in attribute macros reached by a path through a standard prelude
//! (`#[::core::prelude::v1::derive(..)]`, `#[std::prelude::v1::test]`) and for built-in
//! attributes shadowed by attribute macros of the `macro_use` prelude (QA round 4, group B).

use std::sync::Arc;

use rover_base::experiments::RsExperiments;
use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    HighlightFlags, RsInspectionsTestBase, RsResolveTestBase, RsTypificationTestBase,
};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn unresolved_references(descriptor: ProjectDescriptor) -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection("RsUnresolvedReferenceInspection")
        .hooks(engine())
        .descriptor(descriptor)
        .experimental_feature(RsExperiments::EVALUATE_BUILD_SCRIPTS, true)
        .experimental_feature(RsExperiments::PROC_MACROS, true)
}

fn resolve(descriptor: ProjectDescriptor) -> RsResolveTestBase {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(descriptor)
        .experimental_feature(RsExperiments::EVALUATE_BUILD_SCRIPTS, true)
        .experimental_feature(RsExperiments::PROC_MACROS, true)
}

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .experimental_feature(RsExperiments::EVALUATE_BUILD_SCRIPTS, true)
        .experimental_feature(RsExperiments::PROC_MACROS, true)
}

fn with_attr_macro_dependency() -> ProjectDescriptor {
    ProjectDescriptor::WithStdlibAndDependency
}

#[test]
fn item_with_derive_by_prelude_path_is_resolved() {
    unresolved_references(ProjectDescriptor::WithStdlib).check_by_text(
        r#"
        #[::core::prelude::v1::derive(Clone, Copy, Debug)]
        pub struct Plain {
            pub a: u32,
        }

        #[std::prelude::rust_2021::derive(Clone)]
        pub enum E { A }

        pub fn plain() -> Plain {
            let _ = E::A;
            Plain { a: 1 }
        }
    "#,
    );
}

#[test]
fn struct_declared_by_macro_with_derive_by_prelude_path() {
    resolve(ProjectDescriptor::WithStdlib).resolve_by_file_tree(
        r#"
    //- main.rs
        macro_rules! s {
            ($(pub struct $i:ident { $($field:tt)* })*) => ($(
                #[::core::prelude::v1::derive(Clone, Copy)]
                pub struct $i { $($field)* }
            )*);
        }
        s! {
            pub struct rlimit { pub rlim_cur: u64 }
        }
        fn f() -> rlimit { todo!() }
                //^ main.rs
    "#,
    );
}

#[test]
fn derive_by_prelude_path_implements_trait() {
    typification().test_expr(
        r#"
        #[::core::prelude::v1::derive(Clone, Copy)]
        struct Plain;
        fn f(p: &Plain) {
            let c = p.clone();
            c;
          //^ Plain
        }
    "#,
    );
}

#[test]
fn test_attribute_by_prelude_path() {
    unresolved_references(ProjectDescriptor::WithStdlib).check_by_text(
        r#"
        #[std::prelude::v1::test]
        fn builtin_by_path() {}

        #[::core::prelude::v1::test]
        fn builtin_by_core_path() {}
    "#,
    );
}

#[test]
fn test_attribute_shadowed_by_macro_use_attr_macro() {
    unresolved_references(with_attr_macro_dependency()).check_by_file_tree(
        r#"
    //- dep-proc-macro/lib.rs
        use proc_macro::TokenStream;

        #[proc_macro_attribute]
        pub fn test(attr: TokenStream, item: TokenStream) -> TokenStream {
            item
        }
    //- main.rs
        #[macro_use]
        extern crate dep_proc_macro;/*caret*/

        #[test]
        #[deps(SOME_BINARY)]
        fn uses_custom_test() {}

        #[std::prelude::v1::test]
        fn builtin_by_path() {}
    "#,
        HighlightFlags::ERRORS,
        false,
    );
}

#[test]
fn shadowed_test_attribute_resolves_to_macro_use_attr_macro() {
    resolve(with_attr_macro_dependency()).stub_only_resolve(
        r#"
    //- dep-proc-macro/lib.rs
        use proc_macro::TokenStream;

        #[proc_macro_attribute]
        pub fn test(attr: TokenStream, item: TokenStream) -> TokenStream {
            item
        }
    //- main.rs
        #[macro_use]
        extern crate dep_proc_macro;

        #[test]
        //^ dep-proc-macro/lib.rs
        #[deps(SOME_BINARY)]
        fn uses_custom_test() {}
    "#,
    );
}

#[test]
fn shadowed_test_attribute_keeps_function() {
    resolve(with_attr_macro_dependency()).resolve_by_file_tree(
        r#"
    //- dep-proc-macro/lib.rs
        use proc_macro::TokenStream;

        #[proc_macro_attribute]
        pub fn test(attr: TokenStream, item: TokenStream) -> TokenStream {
            item
        }
    //- main.rs
        #[macro_use]
        extern crate dep_proc_macro;

        #[test]
        fn uses_custom_test() {}

        fn main() {
            uses_custom_test();
        } //^ main.rs
    "#,
    );
}

#[test]
fn unused_attr_macro_does_not_shadow_test_attribute() {
    unresolved_references(with_attr_macro_dependency()).check_by_file_tree(
        r#"
    //- dep-proc-macro/lib.rs
        use proc_macro::TokenStream;

        #[proc_macro_attribute]
        pub fn bench(attr: TokenStream, item: TokenStream) -> TokenStream {
            item
        }
    //- main.rs
        extern crate dep_proc_macro;/*caret*/

        #[test]
        fn plain_test() {}
    "#,
        HighlightFlags::ERRORS,
        false,
    );
}

#[test]
fn anonymous_metavariable_matches_fragment() {
    resolve(ProjectDescriptor::WithStdlib).resolve_by_file_tree(
        r#"
    //- main.rs
        macro_rules! custom_struct {
            (found_exhaustive_attr: $_:tt, #[exhaustive] $name:ident) => {
                custom_struct!(found_exhaustive_attr: true, $name);
            };
            (found_exhaustive_attr: true, $name:ident) => {
                pub struct $name { pub a: u8 }
            };
        }
        custom_struct!(found_exhaustive_attr: false, #[exhaustive] Exhaustive);
        fn f() -> Exhaustive { todo!() }
                //^ main.rs
    "#,
    );
}
