//! Macro calls in the test code of non-workspace packages are not expanded when building
//! `CrateDefMap`s: `cfg(test)` is enabled for dependencies so that their test items stay
//! resolvable, but their test-only macro calls are never compiled as a part of the workspace.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::RsResolveTestBase;

use crate::engine::RoverEngine;

fn resolve() -> RsResolveTestBase {
    set_unit_test_mode(true);
    RsResolveTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithDependency)
}

#[test]
fn macro_in_dependency_cfg_test_mod_is_not_expanded() {
    resolve().resolve_by_file_tree(
        r#"
    //- main.rs
        fn main() {
            let _ = dep_lib_target::tests::Gen;
        }                                //^ unresolved
    //- dep-lib/lib.rs
        macro_rules! gen { () => { pub struct Gen; }; }
        #[cfg(test)]
        pub mod tests {
            gen!();
            pub struct Plain;
        }
    "#,
    );
}

#[test]
fn plain_item_in_dependency_cfg_test_mod_is_resolved() {
    resolve().resolve_by_file_tree(
        r#"
    //- main.rs
        fn main() {
            let _ = dep_lib_target::tests::Plain;
        }                                //^ dep-lib/lib.rs
    //- dep-lib/lib.rs
        macro_rules! gen { () => { pub struct Gen; }; }
        #[cfg(test)]
        pub mod tests {
            gen!();
            pub struct Plain;
        }
    "#,
    );
}

#[test]
fn macro_in_nested_mod_of_dependency_cfg_test_mod_is_not_expanded() {
    resolve().resolve_by_file_tree(
        r#"
    //- main.rs
        fn main() {
            let _ = dep_lib_target::tests::inner::Gen;
        }                                       //^ unresolved
    //- dep-lib/lib.rs
        macro_rules! gen { () => { pub struct Gen; }; }
        #[cfg(test)]
        pub mod tests {
            pub mod inner {
                gen!();
            }
        }
    "#,
    );
}

#[test]
fn macro_in_dependency_cfg_test_file_mod_is_not_expanded() {
    resolve().resolve_by_file_tree(
        r#"
    //- main.rs
        fn main() {
            let _ = dep_lib_target::tests::Gen;
        }                                //^ unresolved
    //- dep-lib/lib.rs
        macro_rules! gen { () => { pub struct Gen; }; }
        #[cfg(test)]
        pub mod tests;
    //- dep-lib/tests.rs
        gen!();
    "#,
    );
}

#[test]
fn macro_in_dependency_file_mod_with_inner_cfg_test_is_not_expanded() {
    resolve().resolve_by_file_tree(
        r#"
    //- main.rs
        fn main() {
            let _ = dep_lib_target::tests::Gen;
        }                                //^ unresolved
    //- dep-lib/lib.rs
        macro_rules! gen { () => { pub struct Gen; }; }
        pub mod tests;
    //- dep-lib/tests.rs
        #![cfg(test)]
        gen!();
    "#,
    );
}

#[test]
fn cfg_test_macro_call_in_dependency_is_not_expanded() {
    resolve().resolve_by_file_tree(
        r#"
    //- main.rs
        fn main() {
            let _ = dep_lib_target::Gen;
        }                         //^ unresolved
    //- dep-lib/lib.rs
        macro_rules! gen { () => { pub struct Gen; }; }
        #[cfg(test)]
        gen!();
    "#,
    );
}

#[test]
fn macro_in_dependency_outside_of_test_code_is_expanded() {
    resolve().resolve_by_file_tree(
        r#"
    //- main.rs
        fn main() {
            let _ = dep_lib_target::inner::Gen;
        }                                //^ dep-lib/lib.rs
    //- dep-lib/lib.rs
        macro_rules! gen { () => { pub struct Gen; }; }
        #[cfg(any(test, unix, not(unix)))]
        pub mod inner {
            gen!();
        }
    "#,
    );
}

#[test]
fn macro_in_workspace_cfg_test_mod_is_expanded() {
    resolve().resolve_by_file_tree(
        r#"
    //- main.rs
        macro_rules! gen { () => { pub struct Gen; }; }
        #[cfg(test)]
        mod tests {
            gen!();
        }
        fn main() {
            let _ = tests::Gen;
        }                //^ main.rs
    "#,
    );
}
