//! Regression tests for the impl lookup through the impls recorded in `CrateDefMap`s: impls
//! are visible from the crate they are declared in and from its reverse dependencies only, and
//! only when enabled by `#[cfg]`.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::{RsResolveTestBase, RsTypificationTestBase};
use rover_test_harness::hooks::expect_hook;

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn resolve(descriptor: ProjectDescriptor) -> RsResolveTestBase {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(descriptor)
}

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new()
        .hooks(engine())
        .cfg_options(&["intellij_rust"])
}

#[test]
fn impl_in_cfg_disabled_inline_mod() {
    typification().test_expr(
        r#"
        struct S;
        #[cfg(not(intellij_rust))]
        mod disabled {
            impl super::S { pub fn foo(&self) -> u8 { 0 } }
        }
        mod enabled {
            impl super::S { pub fn foo(&self) -> u16 { 0 } }
        }
        fn main() {
            let a = S.foo();
            a;
        } //^ u16
    "#,
    );
}

#[test]
fn impl_in_cfg_disabled_file_mod() {
    typification().stub_only_type_infer(
        r#"
    //- main.rs
        #[cfg(not(intellij_rust))]
        mod disabled;
        mod enabled;
        struct S;
        fn main() {
            let a = S.foo();
            a;
        } //^ u16
    //- disabled.rs
        impl super::S { pub fn foo(&self) -> u8 { 0 } }
    //- enabled.rs
        impl super::S { pub fn foo(&self) -> u16 { 0 } }
    "#,
    );
}

#[test]
fn trait_impl_in_cfg_disabled_function_body() {
    typification().test_expr(
        r#"
        trait Tr { type Item; }
        struct S;
        fn disabled() {
            #[cfg(not(intellij_rust))]
            impl Tr for S { type Item = u8; }
        }
        fn enabled() {
            impl Tr for S { type Item = u16; }
        }
        fn item<T: Tr>(_: T) -> T::Item { unimplemented!() }
        fn main() {
            let a = item(S);
            a;
        } //^ u16
    "#,
    );
}

#[test]
fn impl_in_cfg_disabled_function() {
    typification().test_expr(
        r#"
        struct S;
        #[cfg(not(intellij_rust))]
        fn disabled() {
            impl S { pub fn foo(&self) -> u8 { 0 } }
        }
        fn enabled() {
            impl S { pub fn foo(&self) -> u16 { 0 } }
        }
        fn main() {
            let a = S.foo();
            a;
        } //^ u16
    "#,
    );
}

#[test]
fn impl_nested_in_method_body() {
    typification().test_expr(
        r#"
        struct S;
        struct T;
        impl T {
            fn bar(&self) {
                impl S { fn foo(&self) -> u16 { 0 } }
            }
        }
        fn main() {
            let a = S.foo();
            a;
        } //^ u16
    "#,
    );
}

#[test]
fn impl_in_other_file_is_found_without_loading_its_ast() {
    typification().stub_only_type_infer(
        r#"
    //- main.rs
        mod a;
        mod b;
        fn main() {
            let x = b::S.foo();
            x;
        } //^ u16
    //- a.rs
        impl super::b::S { pub fn foo(&self) -> u16 { 0 } }
    //- b.rs
        pub struct S;
    "#,
    );
}

#[test]
fn trait_impl_generated_by_macro() {
    typification().test_expr(
        r#"
        struct Wrapper<T>(T);
        macro_rules! error_chain {
            () => {
                pub trait ResultExt<T> {
                    fn chain_err(self) -> T;
                }
                impl<T> ResultExt<T> for Wrapper<T> {
                    fn chain_err(self) -> T { self.0 }
                }
            };
        }
        error_chain!();
        fn main() {
            let a = Wrapper(0u16).chain_err();
            a;
        } //^ u16
    "#,
    );
}

#[test]
fn trait_impl_generated_by_macro_in_macro_generated_mod() {
    typification().test_expr(
        r#"
        struct Wrapper<T>(T);
        macro_rules! impl_ext {
            () => {
                pub trait ResultExt<T> {
                    fn chain_err(self) -> T;
                }
                impl<T> ResultExt<T> for crate::Wrapper<T> {
                    fn chain_err(self) -> T { self.0 }
                }
            };
        }
        macro_rules! errors {
            () => { mod errors { impl_ext!(); } };
        }
        errors!();
        use errors::ResultExt;
        fn main() {
            let a = Wrapper(0u16).chain_err();
            a;
        } //^ u16
    "#,
    );
}

#[test]
fn impl_generated_by_macro_under_disabled_cfg() {
    typification().test_expr(
        r#"
        struct S;
        macro_rules! gen_impl {
            ($t:ty) => { impl S { pub fn foo(&self) -> $t { unimplemented!() } } };
        }
        #[cfg(not(intellij_rust))]
        gen_impl!(u8);
        gen_impl!(u16);
        fn main() {
            let a = S.foo();
            a;
        } //^ u16
    "#,
    );
}

#[test]
fn trait_impl_in_dependency() {
    resolve(ProjectDescriptor::WithDependency).stub_only_resolve(
        r#"
    //- main.rs
        use dep_lib_target::{Foo, Tr};
        fn main() {
            Foo.get();
        }     //^ dep-lib/lib.rs
    //- dep-lib/lib.rs
        pub struct Foo;
        pub trait Tr { fn get(&self); }
        impl Tr for Foo { fn get(&self) {} }
    "#,
    );
}

#[test]
fn trait_impl_in_transitive_dependency() {
    resolve(ProjectDescriptor::WithDependency).stub_only_resolve(
        r#"
    //- main.rs
        use dep_lib_target::{Foo, Tr};
        fn main() {
            Foo.get();
        }     //^ trans-lib/lib.rs
    //- dep-lib/lib.rs
        extern crate trans_lib;
        pub use trans_lib::{Foo, Tr};
    //- trans-lib/lib.rs
        pub struct Foo;
        pub trait Tr { fn get(&self); }
        impl Tr for Foo { fn get(&self) {} }
    "#,
    );
}

#[test]
fn trait_impl_in_reverse_dependency_is_not_visible() {
    resolve(ProjectDescriptor::WithDependency).resolve_by_file_tree(
        r#"
    //- main.rs
        extern crate dep_lib_target;
        impl dep_lib_target::Tr for dep_lib_target::Foo { fn get(&self) {} }
    //- dep-lib/lib.rs
        pub struct Foo;
        pub trait Tr { fn get(&self); }
        fn f() {
            Foo.get();
        }     //^ unresolved
    "#,
    );
}

#[test]
fn trait_impl_in_sibling_crate_is_not_visible() {
    resolve(ProjectDescriptor::WithDependency).resolve_by_file_tree(
        r#"
    //- main.rs
        extern crate dep_lib_target;
        fn main() {}
    //- dep-lib-2/lib.rs
        extern crate trans_common_lib;
        impl trans_common_lib::Tr for trans_common_lib::Foo { fn get(&self) -> u8 { 0 } }
    //- trans-common-lib/lib.rs
        pub struct Foo;
        pub trait Tr { fn get(&self) -> u8; }
    //- dep-lib/lib.rs
        extern crate trans_common_lib;
        use trans_common_lib::{Foo, Tr};
        fn f() {
            Foo.get();
        }     //^ unresolved
    "#,
    );
}

fn type_at_marker(fixture: &TestFixture) -> Option<String> {
    let marker = fixture.find_marker("^");
    expect_hook(
        fixture
            .hooks()
            .expr_type_at(fixture.db(), fixture.file_id(), marker.offset, false),
    )
}

#[test]
fn impls_follow_edits_of_other_files() {
    let tree = file_tree_from_text(
        r#"
    //- main.rs
        mod a;
        struct S;
        fn main() {
            let x = S.foo();
            x;
        } //^
    //- a.rs
        fn unrelated() {}
    "#,
    );
    typification().run(|fixture| {
        fixture.create_and_open_file_with_caret_marker(&tree);
        assert_eq!(type_at_marker(fixture).as_deref(), Some("<unknown>"));

        fixture.write_file(
            "a.rs",
            "fn unrelated() {} impl super::S { pub fn foo(&self) -> u16 { 0 } }",
        );
        assert_eq!(type_at_marker(fixture).as_deref(), Some("u16"));

        fixture.write_file(
            "a.rs",
            "fn unrelated() {} #[cfg(not(intellij_rust))] impl super::S { pub fn foo(&self) -> u16 { 0 } }",
        );
        assert_eq!(type_at_marker(fixture).as_deref(), Some("<unknown>"));
    });
}
