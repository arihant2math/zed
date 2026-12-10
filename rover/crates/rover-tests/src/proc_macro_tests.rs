//! Regression tests for procedural macros expanded out of the box: locally imported proc
//! macros, `cfg`-evaluated derive input and the resolution of derive paths.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{RsMacroExpansionTestBase, RsResolveTestBase};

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

#[test]
fn function_like_macro_imported_in_function_body() {
    resolve().check_by_code(
        r#"
        struct Foo;
        impl Foo {
            fn bar(&self) {}
        }     //X

        fn main() {
            use test_proc_macros::function_like_as_is;
            function_like_as_is! {
                fn foo() -> Foo { Foo }
            }
            foo().bar()
        }       //^
    "#,
    );
}

#[test]
fn derive_macro_imported_in_function_body() {
    resolve().check_by_code(
        r#"
        fn main() {
            use test_proc_macros::DeriveImplForFoo;

            #[derive(DeriveImplForFoo)] // impl Foo { fn foo(&self) -> Bar {} }
            struct Foo;
            struct Bar;
            impl Bar {
                fn bar(&self) {}
            }     //X

            Foo.foo().bar()
        }           //^
    "#,
    );
}

#[test]
fn attr_macro_imported_in_function_body() {
    resolve().check_by_code(
        r#"
        fn main() {
            use test_proc_macros::attr_replace_with_attr;

            #[attr_replace_with_attr(impl Foo { fn foo(&self) -> Bar {} })]
            struct S;
            struct Foo;
            struct Bar;
            impl Bar {
                fn bar(&self) {}
            }     //X

            Foo.foo().bar()
        }           //^
    "#,
    );
}

#[test]
fn derive_macro_imported_in_nested_block() {
    resolve().check_by_code(
        r#"
        struct Bar;
        impl Bar {
            fn bar(&self) {}
        }     //X

        fn main() {
            {
                use test_proc_macros::DeriveImplForFoo;
                #[derive(DeriveImplForFoo)] // impl Foo { fn foo(&self) -> Bar {} }
                struct Foo;
                Foo.foo().bar()
            }           //^
        }
    "#,
    );
}

#[test]
fn derive_input_without_cfg_disabled_fields() {
    expansion().do_test(
        r#"
        #[derive(test_proc_macros::DeriveAsIsInNestedMod)]
        struct User {
            id: u64,
            #[cfg(any())]
            #[cfg_attr(any(), doc = "disabled")]
            name: String,
            #[cfg(all())]
            #[cfg_attr(all(), allow(dead_code))]
            #[cfg_attr(any(), allow(unused))]
            email: String,
        }
    "#,
        &[(
            r#"
            mod inner {
                struct User {
                    id: u64,
                    #[cfg(all())]
                    #[allow(dead_code)]
                    email: String,
                }
            }
        "#,
            None,
        )],
    );
}

#[test]
fn derive_input_without_cfg_disabled_variants_and_tuple_fields() {
    expansion().do_test(
        r#"
        #[derive(test_proc_macros::DeriveAsIsInNestedMod)]
        enum E<#[cfg(any())] T, U> {
            #[cfg(any())]
            A,
            B(#[cfg(any())] i32, U),
            #[cfg_attr(all(), cfg(any()))]
            C { x: i32 },
            D { #[cfg(any())] x: i32 }
        }
    "#,
        &[(
            r#"
            mod inner {
                enum E<U> {
                    B(U),
                    D {}
                }
            }
        "#,
            None,
        )],
    );
}

#[test]
fn attr_macro_input_keeps_cfg_disabled_fields() {
    expansion().do_test(
        r#"
        #[test_proc_macros::attr_as_is]
        struct S {
            #[cfg(any())]
            a: i32,
        }
    "#,
        &[(
            r#"
            struct S {
                #[cfg(any())]
                a: i32,
            }
        "#,
            None,
        )],
    );
}

#[test]
fn imported_derive_macro_shadows_std_derive_in_expansion() {
    resolve().check_by_code(
        r#"
        use test_proc_macros::DeriveImplForFoo as Clone;

        #[derive(Clone)] // impl Foo { fn foo(&self) -> Bar {} }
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
fn imported_derive_macro_shadows_std_derive_in_derive_path() {
    resolve().stub_only_resolve(
        r#"
    //- main.rs
        use test_proc_macros::DeriveImplForFoo as Clone;

        #[derive(Clone)]
               //^ ...test-proc-macros/src/lib.rs
        struct Foo;
    "#,
    );
}

#[test]
fn qualified_derive_macro_with_std_derive_name() {
    resolve().stub_only_resolve(
        r#"
    //- main.rs
        mod derives {
            pub use test_proc_macros::DeriveImplForFoo as Debug;
        }

        #[derive(derives::Debug)]
                        //^ ...test-proc-macros/src/lib.rs
        struct Foo;
    "#,
    );
}

#[test]
fn imported_derive_macro_shadows_std_derive_with_stdlib() {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithProcMacroAndStdlib)
        .stub_only_resolve(
            r#"
    //- main.rs
        use test_proc_macros::DeriveImplForFoo as Clone;

        #[derive(Clone, Debug)]
               //^ ...test-proc-macros/src/lib.rs
        struct Foo;
    "#,
        );
}

#[test]
fn std_derive_resolves_to_trait_with_stdlib() {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithProcMacroAndStdlib)
        .stub_only_resolve(
            r#"
    //- main.rs
        use test_proc_macros::DeriveImplForFoo as Clone;

        #[derive(Clone, Debug)]
                      //^ ...fmt/mod.rs
        struct Foo;
    "#,
        );
}

#[test]
fn imported_derive_macro_shadows_std_derive_in_expansion_with_stdlib() {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithProcMacroAndStdlib)
        .check_by_code(
            r#"
        use test_proc_macros::DeriveImplForFoo as Clone;

        #[derive(Clone)] // impl Foo { fn foo(&self) -> Bar {} }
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
fn shadowed_std_derive_does_not_implement_std_trait() {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithProcMacroAndStdlib)
        .check_by_code(
            r#"
        use test_proc_macros::DeriveImplForFoo as Clone;

        #[derive(Clone)]
        struct Foo;

        fn main() {
            Foo.clone();
        }      //^ unresolved
    "#,
        );
}
