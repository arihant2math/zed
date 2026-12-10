//! Regression tests for `#[expect(..)]` lint suppression (`lint_reasons`, Rust 1.81) and the
//! `#[diagnostic::..]` tool attributes (`diagnostic_namespace`, Rust 1.78).

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::harness::{HighlightFlags, RsAnnotatorTestBase, RsInspectionsTestBase};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn inspection(name: &str) -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection(name).hooks(engine())
}

#[test]
fn expect_non_camel_case_types() {
    inspection("RsStructNamingInspection").check_by_text(
        r#"
        #[expect(non_camel_case_types)]
        struct foo;
        #[expect(non_camel_case_types, reason = "FFI name")]
        struct foo_bar;
        #[expect(nonstandard_style)]
        struct baz;
        struct <warning>qux</warning>;
    "#,
    );
}

#[test]
fn expect_in_module() {
    inspection("RsStructNamingInspection").check_by_text(
        r#"
        #[expect(non_camel_case_types)]
        mod space {
            mod planet {
                struct inhabitant;
            }
            #[warn(non_camel_case_types)]
            struct <warning>moon</warning>;
        }
    "#,
    );
}

#[test]
fn inner_expect() {
    inspection("RsStructNamingInspection").check_by_text(
        r#"
        #![expect(non_camel_case_types)]
        struct planet;
    "#,
    );
}

#[test]
fn expect_deprecated() {
    inspection("RsDeprecationInspection").check_by_text(
        r#"
        #[deprecated]
        pub fn old_api() {}

        #[expect(deprecated)]
        fn legacy_caller() { old_api(); }

        fn statement() {
            #[expect(deprecated, reason = "migration in progress")]
            old_api();
        }

        fn main() {
            <warning descr="`old_api` is deprecated">old_api</warning>();
        }
    "#,
    );
}

#[test]
fn expect_unused_variables() {
    inspection("RsLivenessInspection").check_by_text(
        r#"
        #[expect(unused_variables)]
        fn foo(a: i32) { let x = 42; }

        #[expect(unused, reason = "work in progress")]
        fn bar(a: i32) { let x = 42; }

        fn baz(<warning descr="Parameter `a` is never used">a</warning>: i32) {}
    "#,
    );
}

#[test]
fn expect_clippy_lint() {
    inspection("RsNeedlessLifetimesInspection").check_warnings(
        r#"
        #[expect(clippy::needless_lifetimes)]
        fn foo<'a>(p: &'a str) -> &'a str { p }

        #[expect(clippy::complexity)]
        fn bar<'a>(p: &'a str) -> &'a str { p }

        <weak_warning>fn baz<'a>(p: &'a str) -> &'a str</weak_warning> { p }
    "#,
    );
}

#[test]
fn expect_without_parentheses() {
    inspection("RsAttrWithoutParenthesesInspection").check_by_text(
        r#"
        #[<error descr="Malformed `expect` attribute input: missing parentheses">expect</error>]
        struct S;
    "#,
    );
}

/// Every annotator and inspection except the ones that only color the code.
fn diagnostic_passes() -> Vec<&'static str> {
    rover_ide::annotator::ALL_ANNOTATORS
        .iter()
        .map(|(name, _)| *name)
        .filter(|name| !name.contains("Highlighting"))
        .chain(
            rover_ide::inspections::ALL_INSPECTIONS
                .iter()
                .map(|it| it.short_name()),
        )
        .collect()
}

#[test]
fn diagnostic_namespace_and_expect_attributes_emit_no_warnings() {
    RsAnnotatorTestBase::with_annotators(&diagnostic_passes())
        .hooks(engine())
        .mock_rustc_version("1.78.0")
        .check_by_text_with(
            r#"
        #[diagnostic::on_unimplemented(
            message = "`{Self}` cannot be visited",
            label = "not visitable",
            note = "implement `Visit` for `{Self}`",
        )]
        pub trait Visit {
            fn visit(&self) -> u8;
        }

        pub struct S;

        #[diagnostic::do_not_recommend]
        impl Visit for S {
            fn visit(&self) -> u8 { 0 }
        }

        pub fn f<V: Visit>(v: V) -> u8 { v.visit() }

        #[expect(non_camel_case_types, reason = "FFI name")]
        struct foo_bar;

        #[expect(dead_code, unused_variables)]
        fn unused(a: i32) { let _ = foo_bar; }

        fn main() {}
    "#,
            HighlightFlags::WARNINGS,
        );
}
