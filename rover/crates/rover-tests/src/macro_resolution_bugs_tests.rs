//! Regression tests for macro resolution and expansion caching: a file `include!`-ed into
//! several modules, attribute procedural macros applied to struct/impl pairs, invalidation of
//! expansions depending on tracked external files, and span metadata of proc macro requests.

use std::sync::Arc;

use rover_base::experiments::RsExperiments;
use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::RsResolveTestBase;

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn resolve() -> RsResolveTestBase {
    RsResolveTestBase::new().hooks(engine())
}

fn proc_macro_resolve() -> RsResolveTestBase {
    let mut test = resolve()
        .descriptor(ProjectDescriptor::WithProcMacros)
        .experimental_feature(RsExperiments::EVALUATE_BUILD_SCRIPTS, true)
        .experimental_feature(RsExperiments::PROC_MACROS, true)
        .min_rustc_version("1.46.0");
    test.base = test.base.follow_macro_expansions();
    test
}

#[test]
fn include_same_file_in_two_modules_resolves_in_first() {
    resolve().stub_only_resolve_to_containing_file(
        r#"
    //- main.rs
        mod a { include!("generated.rs"); }
        mod b { include!("generated.rs"); }
        fn main() {
            a::generated_fn();
             //^ generated.rs
        }
    //- generated.rs
        pub fn generated_fn() {}
    "#,
    );
}

#[test]
fn include_same_file_in_two_modules_resolves_in_second() {
    resolve().stub_only_resolve_to_containing_file(
        r#"
    //- main.rs
        mod a { include!("generated.rs"); }
        mod b { include!("generated.rs"); }
        fn main() {
            b::generated_fn();
             //^ generated.rs
        }
    //- generated.rs
        pub fn generated_fn() {}
    "#,
    );
}

#[test]
fn include_same_file_in_two_file_modules() {
    resolve().stub_only_resolve_to_containing_file(
        r#"
    //- main.rs
        mod a;
        mod b;
        fn main() {
            a::GENERATED;
             //^ generated.rs
            b::GENERATED;
        }
    //- a.rs
        include!("generated.rs");
    //- b.rs
        include!("generated.rs");
    //- generated.rs
        pub const GENERATED: i32 = 0;
    "#,
    );
}

#[test]
fn include_same_file_in_two_file_modules_second() {
    resolve().stub_only_resolve_to_containing_file(
        r#"
    //- main.rs
        mod a;
        mod b;
        fn main() {
            b::GENERATED;
             //^ generated.rs
        }
    //- a.rs
        include!("generated.rs");
    //- b.rs
        include!("generated.rs");
    //- generated.rs
        pub const GENERATED: i32 = 0;
    "#,
    );
}

#[test]
fn include_same_file_in_two_modules_type_position() {
    resolve().stub_only_resolve_to_containing_file(
        r#"
    //- main.rs
        mod a { include!("generated.rs"); }
        mod b { include!("generated.rs"); }
        fn foo(_: a::Generated, _: b::Generated) {}
                                  //^ generated.rs
    //- generated.rs
        pub struct Generated;
    "#,
    );
}

#[test]
fn include_same_file_in_two_modules_method() {
    resolve().stub_only_resolve_to_containing_file(
        r#"
    //- main.rs
        mod a { include!("generated.rs"); }
        mod b { include!("generated.rs"); }
        fn main() {
            a::Generated.method();
                        //^ generated.rs
        }
    //- generated.rs
        pub struct Generated;
        impl Generated { pub fn method(&self) {} }
    "#,
    );
}

#[test]
fn reference_inside_file_included_twice() {
    resolve().stub_only_resolve_to_containing_file(
        r#"
    //- main.rs
        mod a { include!("generated.rs"); }
        mod b { include!("generated.rs"); }
        fn main() {}
    //- generated.rs
        pub struct Generated;
        pub fn generated() -> Generated { Generated }
                                        //^ generated.rs
    "#,
    );
}

#[test]
fn recursive_include_does_not_hang() {
    resolve().stub_only_resolve_to_containing_file(
        r#"
    //- main.rs
        mod a { include!("generated.rs"); }
        fn main() {
            a::generated();
             //^ generated.rs
        }
    //- generated.rs
        include!("generated.rs");
        pub fn generated() {}
    "#,
    );
}

#[test]
fn mutually_recursive_include_does_not_hang() {
    resolve().stub_only_resolve_to_containing_file(
        r#"
    //- main.rs
        include!("x.rs");
        fn main() {
            from_y();
          //^ y.rs
        }
    //- x.rs
        include!("y.rs");
        pub fn from_x() {}
    //- y.rs
        include!("x.rs");
        pub fn from_y() {}
    "#,
    );
}

#[test]
fn attr_macro_on_struct_and_its_impl() {
    proc_macro_resolve().check_by_code(
        r#"
        use test_proc_macros::attr_as_is;

        #[attr_as_is]
        pub struct Foo;

        #[attr_as_is]
        impl Foo {
            #[attr_as_is]
            pub fn bar(&self) {}
        }        //X

        fn main() {
            Foo.bar();
        }     //^
    "#,
    );
}

#[test]
fn attr_macro_on_struct_and_trait_impl() {
    proc_macro_resolve().check_by_code(
        r#"
        use test_proc_macros::attr_as_is;

        #[attr_as_is]
        pub trait Shape { fn area(&self) -> f64; }

        #[attr_as_is]
        pub struct Square;

        #[attr_as_is]
        impl Shape for Square {
            fn area(&self) -> f64 { 1.0 }
        }    //X

        fn main() {
            Square.area();
        }        //^
    "#,
    );
}

#[test]
fn attr_macro_on_mod_with_attr_macro_items() {
    proc_macro_resolve().check_by_code(
        r#"
        use test_proc_macros::attr_as_is;

        pub struct Context;

        #[attr_as_is]
        pub mod program {
            use super::*;

            #[attr_as_is]
            pub fn initialize(_ctx: Context) {}
        }        //X

        fn main() {
            program::initialize(Context);
        }          //^
    "#,
    );
}

#[test]
fn item_generated_by_attr_macro_on_trait() {
    proc_macro_resolve().check_by_code(
        r#"
        use test_proc_macros::attr_declare_struct_with_name;

        #[attr_declare_struct_with_name(MockFoo)]
        pub trait Foo {}

        impl MockFoo {
            fn expect_bar(&self) {}
        }    //X

        fn main() {
            MockFoo {}.expect_bar();
        }             //^
    "#,
    );
}

#[test]
fn reused_attr_macro_on_many_items() {
    proc_macro_resolve().check_by_code(
        r#"
        use test_proc_macros::attr_as_is;

        #[attr_as_is] pub struct A;
        #[attr_as_is] pub struct B;
        #[attr_as_is] impl A { pub fn a(&self) {} }
        #[attr_as_is] impl B { pub fn b(&self) {} }
        #[attr_as_is] impl A { pub fn c(&self) -> B { B } }
        #[attr_as_is] impl B { pub fn d(&self) {} }
                                    //X
        fn main() {
            A.c().d();
        }       //^
    "#,
    );
}

#[test]
fn attr_macro_in_file_included_twice() {
    proc_macro_resolve().stub_only_resolve(
        r#"
    //- main.rs
        mod a { include!("generated.rs"); }
        mod b { include!("generated.rs"); }
        fn main() {
            b::Generated.method();
                        //^ main.rs
        }
    //- generated.rs
        use test_proc_macros::attr_as_is;
        #[attr_as_is]
        pub struct Generated;
        #[attr_as_is]
        impl Generated { pub fn method(&self) {} }
    "#,
    );
}
