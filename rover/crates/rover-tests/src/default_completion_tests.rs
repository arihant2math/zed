//! Completion of `default` and other associated functions after `Type::`, `Self::`, `T::`,
//! `Trait::` and `<Type as Trait>::`, found by checking the `::default()` calls of real projects.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{RsCompletionSortingTestBase, RsCompletionTestBase};

use crate::engine::RoverEngine;

fn completion() -> RsCompletionTestBase {
    set_unit_test_mode(true);
    RsCompletionTestBase::new().hooks(Arc::new(RoverEngine::new()))
}

fn completion_with_std() -> RsCompletionTestBase {
    completion().descriptor(ProjectDescriptor::WithStdlib)
}

fn sorting() -> RsCompletionSortingTestBase {
    set_unit_test_mode(true);
    RsCompletionSortingTestBase::new().hooks(Arc::new(RoverEngine::new()))
}

#[test]
fn derived_default() {
    completion_with_std().check_contains_completion(
        &["default", "clone"],
        r#"
        #[derive(Default, Clone)]
        struct S { a: i32 }
        fn main() { let _ = S::/*caret*/(); }
    "#,
    );
}

#[test]
fn manual_default_and_inherent_new() {
    completion_with_std().check_contains_completion(
        &["default", "new"],
        r#"
        struct S;
        impl S { fn new() -> Self { S } }
        impl Default for S { fn default() -> Self { S } }
        fn main() { let _ = S::/*caret*/; }
    "#,
    );
}

#[test]
fn blanket_impl() {
    completion().check_contains_completion(
        &["make"],
        r#"
        trait Marker {}
        trait Make { fn make() -> Self; }
        impl<T: Marker> Make for T { fn make() -> Self { loop {} } }
        struct S;
        impl Marker for S {}
        fn main() { let _ = S::/*caret*/; }
    "#,
    );
}

#[test]
fn members_of_default_result() {
    completion_with_std().check_contains_completion(
        &["field", "method"],
        r#"
        #[derive(Default)]
        struct S { field: i32 }
        impl S { fn method(&self) {} }
        fn main() { S::default()./*caret*/ }
    "#,
    );
}

#[test]
fn default_of_type_parameter() {
    completion_with_std().check_contains_completion(
        &["default"],
        r#"
        fn make<T: Default>() -> T { T::/*caret*/() }
    "#,
    );
}

#[test]
fn self_in_inherent_impl() {
    completion_with_std().check_contains_completion(
        &["default", "new"],
        r#"
        #[derive(Default)]
        struct S;
        impl S {
            fn new() -> Self { S }
            fn other() -> Self { Self::/*caret*/() }
        }
    "#,
    );
}

#[test]
fn self_in_trait_impl_completes_all_associated_functions() {
    completion_with_std().check_contains_completion(
        &["default", "new", "from"],
        r#"
        #[derive(Default)]
        struct S;
        impl S { fn new() -> Self { S } }
        impl From<u8> for S {
            fn from(_: u8) -> Self { Self::/*caret*/() }
        }
    "#,
    );
}

#[test]
fn self_in_trait_impl_without_std() {
    completion().check_contains_completion(
        &["create", "new", "make"],
        r#"
        struct S;
        impl S { fn new() -> Self { S } }
        trait Create { fn create() -> Self; }
        impl Create for S { fn create() -> Self { S } }
        trait Make { fn make() -> Self; }
        impl Make for S {
            fn make() -> Self { Self::/*caret*/() }
        }
    "#,
    );
}

#[test]
fn self_type_path_in_trait_impl_is_restricted_to_the_trait() {
    completion().check_not_contains_completion(
        &["Other", "new"],
        r#"
        struct S;
        impl S { fn new() -> Self { S } }
        trait Other { type Other; }
        impl Other for S { type Other = (); }
        trait Tr { type Out; }
        impl Tr for S { type Out = Self::/*caret*/; }
    "#,
    );
}

#[test]
fn trait_path() {
    completion_with_std().check_contains_completion(
        &["default"],
        r#"
        #[derive(Default)]
        struct S { a: i32 }
        fn main() -> S { Default::/*caret*/() }
    "#,
    );
}

#[test]
fn struct_literal_base() {
    completion_with_std().check_contains_completion(
        &["default"],
        r#"
        #[derive(Default)]
        struct S { a: i32, b: i32 }
        fn main() -> S { S { a: 1, ..Default::/*caret*/() } }
    "#,
    );
}

#[test]
fn type_as_trait_path() {
    completion_with_std().check_contains_completion(
        &["default"],
        r#"
        #[derive(Default)]
        struct S;
        fn main() -> S { <S as Default>::/*caret*/() }
    "#,
    );
}

#[test]
fn type_as_trait_path_does_not_complete_macros() {
    completion().check_not_contains_completion(
        &["my_macro"],
        r#"
        macro_rules! my_macro { () => {}; }
        struct S;
        trait Make { fn make() -> Self; }
        impl Make for S { fn make() -> Self { S } }
        fn main() { <S as Make>::/*caret*/ }
    "#,
    );
}

#[test]
fn std_collections() {
    for ty in [
        "Vec::<i32>",
        "String",
        "std::collections::HashMap::<u8, u8>",
        "Option::<i32>",
    ] {
        let code = format!("fn main() {{ let _ = {ty}::/*caret*/(); }}");
        completion_with_std().check_contains_completion(&["default"], &code);
    }
    for ty in [
        "Vec::<i32>",
        "String",
        "std::collections::HashMap::<u8, u8>",
    ] {
        let code = format!("fn main() {{ let _ = {ty}::/*caret*/(); }}");
        completion_with_std().check_contains_completion(&["new"], &code);
    }
}

#[test]
fn constructors_first() {
    sorting().do_test(
        r#"
        struct S;
        impl S {
            fn helper() {}
            fn with(x: i32) -> S { S }
            fn method(&self) {}
        }
        trait Make { fn make() -> Self; fn other(); }
        impl Make for S { fn make() -> Self { S } fn other() {} }
        fn main() { S::/*caret*/ }
    "#,
        &[
            ("RsFunction", "make"),
            ("RsFunction", "with"),
            ("RsFunction", "helper"),
            ("RsFunction", "other"),
            ("RsFunction", "method"),
        ],
    );
}

#[test]
fn same_trait_member_of_several_impls_once() {
    completion().do_single_completion(
        r#"
        struct W<T>(T);
        trait Make { fn make() -> Self; }
        impl Make for W<u8> { fn make() -> Self { W(0) } }
        impl Make for W<u16> { fn make() -> Self { W(0) } }
        fn main() { W::/*caret*/ }
    "#,
        r#"
        struct W<T>(T);
        trait Make { fn make() -> Self; }
        impl Make for W<u8> { fn make() -> Self { W(0) } }
        impl Make for W<u16> { fn make() -> Self { W(0) } }
        fn main() { W::make()/*caret*/ }
    "#,
    );
}
