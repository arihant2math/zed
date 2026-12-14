//! Regression tests for `#![cfg_attr(not(test), no_std)]` crates: the `#[cfg(test)]` code of a
//! workspace crate is analyzed, so `std` must be in its extern prelude and the `std` prelude must
//! apply, while plain `#![no_std]` crates stay core/alloc-only.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    RsInspectionsTestBase, RsResolveTestBase, RsTypificationTestBase,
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
}

fn unresolved_references() -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection("RsUnresolvedReferenceInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

#[test]
fn std_path_in_test_module() {
    resolve(ProjectDescriptor::WithStdlib).stub_only_resolve(
        r#"
    //- lib.rs
        #![cfg_attr(not(test), no_std)]
        #[cfg(test)]
        mod tests {
            use std::collections::HashMap;
                                //^ ...collections/hash/map.rs
        }
    "#,
    );
}

#[test]
fn std_macro_in_test_module() {
    resolve(ProjectDescriptor::WithStdlib).stub_only_resolve(
        r#"
    //- lib.rs
        #![cfg_attr(not(test), no_std)]
        #[cfg(test)]
        mod tests {
            fn f() {
                println!("{}", 1);
              //^ ...std/src/macros.rs
            }
        }
    "#,
    );
}

#[test]
fn std_path_with_cfg_attr_no_std_among_other_attributes() {
    resolve(ProjectDescriptor::WithStdlib).stub_only_resolve(
        r#"
    //- lib.rs
        #![cfg_attr(not(test), no_std, allow(unused))]
        #[cfg(test)]
        mod tests {
            use std::thread;
                    //^ ...std/src/thread/mod.rs
        }
    "#,
    );
}

#[test]
fn plain_no_std_still_excludes_std() {
    resolve(ProjectDescriptor::WithStdlib).stub_only_resolve(
        r#"
    //- lib.rs
        #![no_std]
        #[cfg(test)]
        mod tests {
            use std::sync::Mutex;
                         //^ unresolved
        }
    "#,
    );
}

#[test]
fn plain_no_std_still_excludes_std_prelude() {
    resolve(ProjectDescriptor::WithStdlib).stub_only_resolve(
        r#"
    //- lib.rs
        #![no_std]
        fn foo(v: Vec<u8>) {}
                //^ unresolved
    "#,
    );
}

#[test]
fn no_std_when_not_test_in_dependency_stays_no_std() {
    resolve(ProjectDescriptor::WithStdlibAndDependency).stub_only_resolve(
        r#"
    //- main.rs
        fn main() {
            dep_lib_target::foo();
        }                 //^ dep-lib/lib.rs
    //- dep-lib/lib.rs
        #![cfg_attr(not(test), no_std)]
        pub fn foo() {}
        #[cfg(test)]
        mod tests {
            use std::sync::Mutex;
        }
    "#,
    );
}

#[test]
fn method_through_std_deref_impl_in_test_module() {
    resolve(ProjectDescriptor::WithStdlib).check_by_code_in(
        r#"
        #![cfg_attr(not(test), no_std)]
        pub struct Inner;
        impl Inner {
            pub fn put(&self, key: u32, value: u32) {}
                 //X
        }
        #[cfg(test)]
        mod tests {
            use std::ops::Deref;
            use super::Inner;
            struct Guard(Inner);
            impl Deref for Guard {
                type Target = Inner;
                fn deref(&self) -> &Inner { &self.0 }
            }
            fn f(g: Guard) {
                g.put(1, 2);
                //^
            }
        }
    "#,
        "lib.rs",
    );
}

#[test]
fn std_types_in_test_module_infer() {
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .test_expr(
            r#"
        #![cfg_attr(not(test), no_std)]
        #[cfg(test)]
        mod tests {
            use std::collections::HashMap;
            use std::sync::Mutex;
            fn f() {
                let total = Mutex::new(HashMap::<u32, u32>::new());
                let values = vec![1u32, 2, 3];
                (total, values);
              //^ (Mutex<HashMap<u32, u32, RandomState>>, Vec<u32, Global>)
            }
        }
    "#,
        );
}

#[test]
fn no_unresolved_references_in_test_module() {
    unresolved_references().check_by_text(
        r#"
        #![cfg_attr(not(test), no_std)]
        extern crate alloc;
        use alloc::vec::Vec;
        pub fn sum(values: &[u32]) -> u32 { values.iter().sum() }
        pub fn evens(limit: u32) -> Vec<u32> { (0..limit).filter(|v| v % 2 == 0).collect() }
        #[cfg(test)]
        mod tests {
            use std::collections::HashMap;
            use std::sync::Mutex;
            use std::thread;
            use super::*;
            fn sums_in_threads() {
                let total = Mutex::new(HashMap::new());
                thread::scope(|s| {
                    s.spawn(|| total.lock().unwrap().insert(1, sum(&evens(10))));
                });
                let values: Vec<u32> = vec![1, 2, 3];
                println!("{values:?} {:?}", total.lock().unwrap());
            }
        }
    "#,
    );
}
