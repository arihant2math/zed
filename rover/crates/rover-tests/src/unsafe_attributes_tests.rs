//! Tests of `#[unsafe(...)]` attributes (`unsafe_attributes`, Rust 1.82, required for
//! `no_mangle`, `export_name` and `link_section` in Edition 2024).

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_cargo::project::workspace::Edition;
use rover_test_harness::harness::{RsAnnotatorTestBase, RsInspectionsTestBase};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn attr_annotator(edition: Edition) -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&["RsAttrErrorAnnotator"])
        .hooks(engine())
        .edition(edition)
}

fn inspection(name: &str) -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection(name).hooks(engine())
}

#[test]
fn unsafe_attributes_are_accepted() {
    attr_annotator(Edition::Edition2024).check_by_text(
        r#"
        #![unsafe(no_mangle)]
        #[unsafe(no_mangle)]
        pub extern "C" fn MyExport() {}
        #[unsafe(export_name = "foo")]
        pub extern "C" fn bar() {}
        #[unsafe(link_section = ".text")]
        static INIT: u32 = 1;
        #[cfg_attr(unix, unsafe(no_mangle))]
        pub extern "C" fn baz() {}
        #[unsafe(naked)]
        pub extern "C" fn naked() {}
    "#,
    );
}

#[test]
fn unsafe_attributes_without_unsafe_in_edition_2024() {
    attr_annotator(Edition::Edition2024).check_by_text(
        r#"
        #[<error descr="Unsafe attribute used without unsafe">no_mangle</error>]
        pub extern "C" fn foo() {}
        #[<error descr="Unsafe attribute used without unsafe">export_name</error> = "bar"]
        pub extern "C" fn bar() {}
        #[<error descr="Unsafe attribute used without unsafe">link_section</error> = ".text"]
        static INIT: u32 = 1;
        #[cfg_attr(unix, <error descr="Unsafe attribute used without unsafe">no_mangle</error>)]
        pub extern "C" fn baz() {}
        #[inline]
        fn inlined() {}
    "#,
    );
}

#[test]
fn unsafe_attributes_without_unsafe_before_edition_2024() {
    attr_annotator(Edition::Edition2021).check_by_text(
        r#"
        #[no_mangle]
        pub extern "C" fn foo() {}
        #[export_name = "bar"]
        pub extern "C" fn bar() {}
        #[link_section = ".text"]
        static INIT: u32 = 1;
        #[unsafe(no_mangle)]
        pub extern "C" fn baz() {}
    "#,
    );
}

#[test]
fn wrap_no_mangle_in_unsafe() {
    attr_annotator(Edition::Edition2024).check_fix_by_text(
        "Wrap the attribute in `unsafe(...)`",
        r#"
        #[<error descr="Unsafe attribute used without unsafe">no_mangle/*caret*/</error>]
        pub extern "C" fn foo() {}
    "#,
        r#"
        #[unsafe(no_mangle)]
        pub extern "C" fn foo() {}
    "#,
    );
}

#[test]
fn wrap_export_name_in_unsafe() {
    attr_annotator(Edition::Edition2024).check_fix_by_text(
        "Wrap the attribute in `unsafe(...)`",
        r#"
        #[<error descr="Unsafe attribute used without unsafe">export_name/*caret*/</error> = "bar"]
        pub extern "C" fn foo() {}
    "#,
        r#"
        #[unsafe(export_name = "bar")]
        pub extern "C" fn foo() {}
    "#,
    );
}

#[test]
fn wrap_attribute_in_cfg_attr_in_unsafe() {
    attr_annotator(Edition::Edition2024).check_fix_by_text(
        "Wrap the attribute in `unsafe(...)`",
        r#"
        #[cfg_attr(unix, <error descr="Unsafe attribute used without unsafe">link_section/*caret*/</error> = ".text")]
        static INIT: u32 = 1;
    "#,
        r#"
        #[cfg_attr(unix, unsafe(link_section = ".text"))]
        static INIT: u32 = 1;
    "#,
    );
}

#[test]
fn safe_attribute_in_unsafe() {
    attr_annotator(Edition::Edition2021).check_by_text(
        r#"
        #[<error descr="`inline` is not an unsafe attribute">unsafe</error>(inline)]
        fn foo() {}
        #[cfg_attr(unix, <error descr="`must_use` is not an unsafe attribute">unsafe</error>(must_use))]
        fn bar() -> u8 { 0 }
    "#,
    );
}

#[test]
fn remove_unsafe_from_safe_attribute() {
    attr_annotator(Edition::Edition2024).check_fix_by_text(
        "Remove `unsafe`",
        r#"
        #[<error descr="`inline` is not an unsafe attribute">unsafe/*caret*/</error>( inline )]
        fn foo() {}
    "#,
        r#"
        #[inline]
        fn foo() {}
    "#,
    );
}

#[test]
fn naming_lint_respects_unsafe_no_mangle() {
    inspection("RsFunctionNamingInspection").check_by_text(
        r#"
        #[unsafe(no_mangle)]
        pub extern "C" fn MyExport() {}
        #[no_mangle]
        pub extern "C" fn OtherExport() {}
        #[unsafe(no_mangle)]
        pub unsafe extern fn ThirdExport() {}
        #[unsafe(no_mangle)]
        pub fn <warning descr="Function `Foo` should have a snake case name such as `foo`">Foo</warning>() {}
    "#,
    );
}

#[test]
fn unsafe_attributes_are_not_unresolved() {
    inspection("RsUnresolvedReferenceInspection")
        .edition(Edition::Edition2024)
        .check_by_text(
            r#"
        #[unsafe(no_mangle)]
        pub extern "C" fn foo() {}
        #[unsafe(export_name = "bar")]
        pub extern "C" fn bar() {}
        #[unsafe(link_section = ".text")]
        static INIT: u32 = 1;
    "#,
        );
}
