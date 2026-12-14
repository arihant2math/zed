//! Regression tests for empty `match` expressions on uninhabited types (QA round 4, group G).

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{RsInspectionsTestBase, RsTypificationTestBase};

use crate::engine::RoverEngine;

fn non_exhaustive_match() -> RsInspectionsTestBase {
    set_unit_test_mode(true);
    RsInspectionsTestBase::with_inspection("RsNonExhaustiveMatchInspection")
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn unreachable_patterns() -> RsInspectionsTestBase {
    set_unit_test_mode(true);
    RsInspectionsTestBase::with_inspection("RsUnreachablePatternsInspection")
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn typification() -> RsTypificationTestBase {
    set_unit_test_mode(true);
    RsTypificationTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
}

#[test]
fn infallible_is_never_type() {
    typification().test_expr(
        r#"
        use std::convert::Infallible;
        fn f(x: Infallible) {
            x;
          //^ !
        }
    "#,
    );
}

#[test]
fn empty_match_on_std_infallible() {
    non_exhaustive_match().check_by_text(
        r#"
        use std::convert::Infallible;
        pub fn never(x: Infallible) -> u32 {
            match x {}
        }
        pub fn core_path(x: core::convert::Infallible) -> u32 {
            match x {}
        }
    "#,
    );
}

#[test]
fn empty_match_on_infallible_error_of_result() {
    non_exhaustive_match().check_by_text(
        r#"
        use std::convert::Infallible;
        pub fn unwrap(r: Result<u32, Infallible>) -> u32 {
            match r {
                Ok(v) => v,
                Err(e) => match e {},
            }
        }
    "#,
    );
}

#[test]
fn empty_match_on_never_type() {
    non_exhaustive_match().check_by_text(
        r#"
        #![feature(never_type)]
        pub fn never(x: !) -> u32 {
            match x {}
        }
    "#,
    );
}

#[test]
fn empty_match_on_local_empty_enum() {
    non_exhaustive_match().check_by_text(
        r#"
        pub enum Void {}
        pub fn void(v: Void) -> String {
            match v {}
        }
    "#,
    );
}

#[test]
fn missing_err_arm_on_infallible_result_is_still_checked() {
    non_exhaustive_match().check_by_text(
        r#"
        use std::convert::Infallible;
        pub fn unwrap(r: Result<u32, Infallible>) -> u32 {
            <error descr="Match must be exhaustive [E0004]">match</error> r {
                Ok(v) => v,
            }
        }
    "#,
    );
}

#[test]
fn wildcard_arm_on_never_type() {
    unreachable_patterns().check_by_text(
        r#"
        use std::convert::Infallible;
        pub fn never(x: Infallible) -> u32 {
            match x {
                _ => 0,
            }
        }
        pub fn twice(x: Infallible) -> u32 {
            match x {
                _ => 0,
                <warning descr="Unreachable pattern">_</warning> => 1,
            }
        }
    "#,
    );
}
