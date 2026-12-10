//! Regression tests for `unsafe extern` blocks and their `safe` and `unsafe` items.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_cargo::project::workspace::Edition;
use rover_test_harness::harness::{HighlightFlags, RsAnnotatorTestBase};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn annotator(name: &str, edition: Edition) -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&[name])
        .hooks(engine())
        .edition(edition)
}

fn unsafe_expressions(edition: Edition) -> RsAnnotatorTestBase {
    annotator("RsUnsafeExpressionAnnotator", edition)
}

fn syntax_errors(edition: Edition) -> RsAnnotatorTestBase {
    annotator("RsSyntaxErrorsAnnotator", edition)
}

const SAFE_ITEMS_USAGES: &str = r#"
    unsafe extern "C" {
        pub safe fn sqrt(x: f64) -> f64;
        pub safe static MAGIC: u32;
        pub unsafe fn raw_op();
        fn implicit();
        static IMPLICIT: u32;
        unsafe static EXPLICIT: u32;
    }

    fn caller() -> f64 {
        let _ = MAGIC;
        let _ = <error descr="Use of extern static is unsafe and requires unsafe function or block [E0133]">IMPLICIT</error>;
        let _ = <error descr="Use of extern static is unsafe and requires unsafe function or block [E0133]">EXPLICIT</error>;
        <error descr="Call to unsafe function requires unsafe function or block [E0133]">raw_op()</error>;
        <error descr="Call to unsafe function requires unsafe function or block [E0133]">implicit()</error>;
        sqrt(4.0)
    }
"#;

#[test]
fn safe_items_need_no_unsafe_block() {
    unsafe_expressions(Edition::Edition2024).check_errors(SAFE_ITEMS_USAGES);
}

#[test]
fn safe_items_need_no_unsafe_block_in_edition_2021() {
    unsafe_expressions(Edition::Edition2021).check_errors(SAFE_ITEMS_USAGES);
}

#[test]
fn safe_items_from_stubs_need_no_unsafe_block() {
    unsafe_expressions(Edition::Edition2024).check_by_file_tree(
        r#"
    //- main.rs
        mod ffi;
        use ffi::*;

        fn main() {/*caret*/
            let _ = MAGIC;
            sqrt(4.0);
            <error descr="Call to unsafe function requires unsafe function or block [E0133]">raw_op()</error>;
        }
    //- ffi.rs
        unsafe extern "C" {
            pub safe fn sqrt(x: f64) -> f64;
            pub safe static MAGIC: u32;
            pub unsafe fn raw_op();
        }
    "#,
        HighlightFlags::ERRORS,
        true,
    );
}

#[test]
fn safe_calls_inside_unsafe_block_are_not_highlighted() {
    unsafe_expressions(Edition::Edition2024)
        .register_color_severities()
        .check_by_text_with(
            r#"
        unsafe extern "C" {
            safe fn f();
            unsafe fn g();
        }

        fn main() {
            unsafe {
                f();
                <UNSAFE_CODE descr="Call to unsafe function">g</UNSAFE_CODE>();
            }
        }
    "#,
            HighlightFlags::INFO,
        );
}

#[test]
fn unsafe_extern_block_is_valid() {
    for edition in [Edition::Edition2021, Edition::Edition2024] {
        syntax_errors(edition).check_errors(
            r#"
            unsafe extern "C" {
                safe fn f();
                pub safe static S: i32;
                unsafe fn g();
                pub unsafe static U: i32;
                fn h();
                static mut M: i32;
            }
            pub unsafe extern {}
        "#,
        );
    }
}

#[test]
fn extern_block_without_unsafe_in_edition_2024() {
    syntax_errors(Edition::Edition2024).check_errors(
        r#"
        <error descr="Extern blocks must be unsafe">extern "C"</error> { fn f(); }
        pub <error descr="Extern blocks must be unsafe">extern</error> {}
        unsafe extern "C" { fn g(); }
    "#,
    );
}

#[test]
fn extern_block_without_unsafe_in_edition_2021() {
    syntax_errors(Edition::Edition2021).check_errors(
        r#"
        extern "C" { fn f(); }
        extern {}
    "#,
    );
}

#[test]
fn add_unsafe_to_extern_block() {
    syntax_errors(Edition::Edition2024).check_fix_by_text(
        "Add unsafe to extern block",
        r#"
        pub <error descr="Extern blocks must be unsafe">extern/*caret*/ "C"</error> { fn f(); }
    "#,
        r#"
        pub unsafe extern "C" { fn f(); }
    "#,
    );
}

#[test]
fn safety_qualifiers_in_extern_block_without_unsafe() {
    syntax_errors(Edition::Edition2021).check_errors(
        r#"
        extern "C" {
            <error descr="Items in `extern` blocks without an `unsafe` qualifier cannot have safety qualifiers">safe</error> fn f();
            <error descr="Foreign function `g` cannot have the `unsafe` qualifier">unsafe</error> fn g();
            <error descr="Items in `extern` blocks without an `unsafe` qualifier cannot have safety qualifiers">safe</error> static S: i32;
            <error descr="Items in `extern` blocks without an `unsafe` qualifier cannot have safety qualifiers">unsafe</error> static U: i32;
        }
    "#,
    );
}

#[test]
fn safety_qualifiers_outside_extern_blocks() {
    syntax_errors(Edition::Edition2024).check_errors(
        r#"
        <error descr="Items outside of `unsafe extern { }` cannot be declared with `safe` safety qualifier">safe</error> fn f() {}
        <error descr="Items outside of `unsafe extern { }` cannot be declared with `safe` safety qualifier">safe</error> static S: i32 = 0;
        <error descr="Static items cannot be declared with `unsafe` safety qualifier outside of `extern` block">unsafe</error> static U: i32 = 0;
        struct A;
        impl A {
            <error descr="Items outside of `unsafe extern { }` cannot be declared with `safe` safety qualifier">safe</error> fn g() {}
        }
    "#,
    );
}
