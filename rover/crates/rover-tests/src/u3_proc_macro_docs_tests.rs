//! Regression tests for items with attribute procedural macros whose doc comments contain
//! backslashes (lowered to `#[doc]` attributes for the macro), and for items whose attribute
//! macro fails to expand, which are kept unexpanded.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    RsCompletionTestBase, RsMacroExpansionTestBase, RsResolveTestBase, RsTypificationTestBase,
};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn resolve() -> RsResolveTestBase {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithProcMacros)
}

fn expansion() -> RsMacroExpansionTestBase {
    RsMacroExpansionTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithProcMacros)
}

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithProcMacros)
}

fn completion() -> RsCompletionTestBase {
    RsCompletionTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithProcMacros)
}

#[test]
fn doc_comment_with_backslashes_is_escaped_for_attr_macro() {
    expansion().do_test(
        r#"
        use test_proc_macros::attr_as_is;

        /// A line break: \
        /** Escapes: `[\\]`, `[\"]`, `[\n]`. */
        #[attr_as_is]
        struct Length;
    "#,
        &[(
            r#"
            #[doc = " A line break: \\"]
            #[doc = " Escapes: `[\\\\]`, `[\\\"]`, `[\\n]`. "]
            struct Length;
        "#,
            None,
        )],
    );
}

#[test]
fn method_of_item_with_attr_macro_and_backslash_in_doc_comment() {
    resolve().check_by_code(
        r#"
        use test_proc_macros::attr_as_is;

        /// A length, e.g. `{2.54cm}`:
        /// ```example
        /// #(3em + 5pt).em \
        /// ```
        #[attr_as_is]
        pub struct Length { pub abs: f64 }

        impl Length {
            pub fn zero() -> Self { Length { abs: 0.0 } }
        }        //X

        /// Escapes: `[\\]` for a backslash, `[\"]` for a quote.
        #[attr_as_is]
        pub struct Str;

        fn f(_: Str) { Length::zero(); }
                             //^
    "#,
    );
}

#[test]
fn struct_with_failing_attr_macro_is_kept() {
    resolve().check_by_code(
        r#"
        use test_proc_macros::attr_declare_struct_with_name;

        #[attr_declare_struct_with_name]
        pub struct Length { pub abs: f64 }
                 //X
        fn f(l: Length) {}
              //^
    "#,
    );
}

#[test]
fn field_of_struct_with_failing_attr_macro() {
    resolve().check_by_code(
        r#"
        use test_proc_macros::attr_declare_struct_with_name;

        #[attr_declare_struct_with_name]
        pub struct Length { pub abs: f64 }
                               //X
        fn f(l: Length) -> f64 { l.abs }
                                 //^
    "#,
    );
}

#[test]
fn method_of_impl_with_failing_attr_macro() {
    resolve().check_by_code(
        r#"
        use test_proc_macros::attr_declare_struct_with_name;

        #[attr_declare_struct_with_name]
        pub struct Length;

        #[attr_declare_struct_with_name]
        impl Length {
            pub fn zero() -> Self { Length }
        }        //X

        fn f() { Length::zero(); }
                       //^
    "#,
    );
}

#[test]
fn function_with_failing_attr_macro_is_kept() {
    resolve().check_by_code(
        r#"
        use test_proc_macros::attr_declare_struct_with_name;

        #[attr_declare_struct_with_name]
        pub fn length() -> u32 { 0 }
             //X
        fn f() { length(); }
               //^
    "#,
    );
}

#[test]
fn body_of_function_with_failing_attr_macro_is_analyzed() {
    typification().test_expr(
        r#"
        use test_proc_macros::attr_declare_struct_with_name;

        #[attr_declare_struct_with_name]
        pub struct Length { pub abs: f64 }

        #[attr_declare_struct_with_name]
        fn f() {
            let l = Length { abs: 0.0 };
            let x = l.abs;
            x;
          //^ f64
        }
    "#,
    );
}

#[test]
fn derive_of_struct_with_failing_attr_macro_is_expanded() {
    resolve().check_by_code(
        r#"
        use test_proc_macros::{attr_declare_struct_with_name, DeriveImplForFoo};

        #[attr_declare_struct_with_name]
        #[derive(DeriveImplForFoo)] // impl Foo { fn foo(&self) -> Bar {} }
        struct Foo;
        struct Bar;
        impl Bar {
            fn bar(&self) {}
        }     //X

        fn main() {
            Foo.foo().bar()
        }           //^
    "#,
    );
}

#[test]
fn type_of_field_of_struct_with_failing_attr_macro() {
    typification().test_expr(
        r#"
        use test_proc_macros::attr_declare_struct_with_name;

        #[attr_declare_struct_with_name]
        pub struct Length { pub abs: f64 }

        fn f(l: Length) {
            let x = l.abs;
            x;
          //^ f64
        }
    "#,
    );
}

#[test]
fn completion_of_field_of_struct_with_failing_attr_macro() {
    completion().check_contains_completion(
        &["abs"],
        r#"
        use test_proc_macros::attr_declare_struct_with_name;

        #[attr_declare_struct_with_name]
        pub struct Length { pub abs: f64 }

        fn f(l: Length) {
            l./*caret*/
        }
    "#,
    );
}
