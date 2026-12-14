//! Regression tests for method and operator selection on references (QA round 4, group E).

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{RsInspectionsTestBase, RsTypificationTestBase};

use crate::engine::RoverEngine;

fn typification() -> RsTypificationTestBase {
    set_unit_test_mode(true);
    RsTypificationTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn type_check() -> RsInspectionsTestBase {
    set_unit_test_mode(true);
    RsInspectionsTestBase::with_inspection("RsTypeCheckInspection")
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
}

#[test]
fn inherent_ref_self_method_wins_over_by_value_trait_method_on_reference() {
    typification().test_expr(
        r#"
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
        struct StateSet(Vec<u32>);
        impl StateSet {
            fn min(&self) -> u32 { 0 }
        }
        fn f(p: &StateSet) {
            let x = p.min();
            x;
          //^ u32
        }
    "#,
    );
}

#[test]
fn inherent_ref_self_method_wins_in_iterator_loop() {
    type_check().check_by_text(
        r#"
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
        pub struct StateSet(Vec<u32>);
        impl StateSet {
            fn min(&self) -> u32 { 0 }
        }
        pub fn minimums(parts: &Vec<StateSet>) -> Vec<u32> {
            let mut out = vec![0; parts.len()];
            for (i, p) in parts.iter().enumerate() {
                out[i] = p.min();
            }
            out
        }
    "#,
    );
}

#[test]
fn trait_method_on_reference_still_found_without_inherent_method() {
    typification().test_expr(
        r#"
        #[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
        struct S;
        fn f(a: &S, b: &S) {
            let x = a.min(b);
            x;
          //^ &S
        }
    "#,
    );
}

#[test]
fn not_of_bool_reference_is_bool() {
    typification().test_expr(
        r#"
        fn f(x: &bool) {
            let y = !x;
            y;
          //^ bool
        }
    "#,
    );
}

#[test]
fn neg_of_integer_reference_is_integer() {
    typification().test_expr(
        r#"
        fn f(x: &i32) {
            let y = -x;
            y;
          //^ i32
        }
    "#,
    );
}

#[test]
fn not_uses_user_impl_output() {
    typification().test_expr(
        r#"
        use std::ops::Not;
        struct A;
        struct B;
        impl Not for A {
            type Output = B;
            fn not(self) -> B { B }
        }
        fn f(a: A) {
            let y = !a;
            y;
          //^ B
        }
    "#,
    );
}

#[test]
fn not_of_bool_reference_has_no_type_mismatch() {
    type_check().check_by_text(
        r#"
        pub fn is_false(x: &bool) -> bool {
            !x
        }
        pub fn neg(x: &i64) -> i64 {
            -x
        }
    "#,
    );
}

#[test]
fn char_try_from_u8_uses_blanket_impl() {
    typification().test_expr(
        r#"
        use std::convert::TryFrom;
        fn f(b: u8) {
            let c = char::try_from(b).unwrap();
            c;
          //^ char
        }
    "#,
    );
}

#[test]
fn char_try_from_u8_has_no_type_mismatch() {
    type_check().check_by_text(
        r#"
        use std::convert::TryFrom;
        pub fn byte_char(b: u8) -> char {
            char::try_from(b).unwrap()
        }
        pub fn code_char(c: u32) -> Option<char> {
            char::try_from(c).ok()
        }
    "#,
    );
}
