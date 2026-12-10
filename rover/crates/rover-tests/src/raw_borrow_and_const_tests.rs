//! Regression tests for the Rust 1.82–1.89 stabilizations of `raw_ref_op`,
//! `const_refs_to_static`, `const_mut_refs` and `generic_arg_infer`.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::harness::{
    RsAnnotatorTestBase, RsInspectionsTestBase, RsTypificationTestBase,
};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn annotator(annotator: &str, rustc_version: &str) -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&[annotator])
        .hooks(engine())
        .mock_rustc_version(rustc_version)
}

fn inspection(inspection: &str, rustc_version: &str) -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection(inspection)
        .hooks(engine())
        .mock_rustc_version(rustc_version)
}

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new().hooks(engine())
}

#[test]
fn raw_borrow_is_stable_since_1_82() {
    annotator("RsErrorAnnotator", "1.82.0").check_errors(
        r#"
        static mut COUNTER: u32 = 0;
        const PTR: *const u32 = &raw const COUNTER;
        fn main() {
            let mut x = 0;
            let _ = &raw const x;
            let _ = &raw mut x;
        }
    "#,
    );
}

#[test]
fn raw_borrow_is_experimental_before_1_82() {
    annotator("RsErrorAnnotator", "1.81.0").check_errors(
        r#"
        fn main() {
            let mut x = 0;
            let _ = &<error descr="`raw address of` syntax is experimental [E0658]">raw</error> const x;
        }
    "#,
    );
}

#[test]
fn raw_borrow_of_mutable_static_is_safe() {
    annotator("RsUnsafeExpressionAnnotator", "1.82.0").check_errors(
        r#"
        static mut COUNTER: u32 = 0;
        extern "C" { static EXTERN: u32; }
        const PTR: *const u32 = &raw const COUNTER;
        fn main() {
            let _ = &raw const COUNTER;
            let _ = &raw mut COUNTER;
            let _ = &raw const (COUNTER);
            let _ = &raw const EXTERN;
            let p = &raw mut COUNTER;
            let _ = &raw mut *p;
        }
    "#,
    );
}

#[test]
fn raw_borrow_of_mutable_static_place_still_requires_unsafe() {
    annotator("RsUnsafeExpressionAnnotator", "1.82.0").check_errors(
        r#"
        struct S { f: u32 }
        static mut COUNTER: u32 = 0;
        static mut S_MUT: S = S { f: 0 };
        fn main() {
            let _ = &<error descr="Use of mutable static is unsafe and requires unsafe function or block [E0133]">COUNTER</error>;
            let _ = &raw const <error descr="Use of mutable static is unsafe and requires unsafe function or block [E0133]">S_MUT</error>.f;
            let _ = <error descr="Use of mutable static is unsafe and requires unsafe function or block [E0133]">COUNTER</error> + 1;
        }
    "#,
    );
}

#[test]
fn raw_borrow_of_mutable_static_requires_unsafe_before_1_82() {
    annotator("RsUnsafeExpressionAnnotator", "1.81.0").check_errors(
        r#"
        #![feature(raw_ref_op)]
        static mut COUNTER: u32 = 0;
        fn main() {
            let _ = &raw const <error descr="Use of mutable static is unsafe and requires unsafe function or block [E0133]">COUNTER</error>;
        }
    "#,
    );
}

#[test]
fn raw_borrow_of_mutable_static_type() {
    typification().test_expr(
        r#"
        static mut COUNTER: u32 = 0;
        fn main() {
            let p = &raw const COUNTER;
            p;
          //^ *const u32
        }
    "#,
    );
    typification().test_expr(
        r#"
        static mut COUNTER: u32 = 0;
        fn main() {
            let p = &raw mut COUNTER;
            p;
          //^ *mut u32
        }
    "#,
    );
}

#[test]
fn const_refers_to_static_since_1_83() {
    inspection("RsConstReferStaticInspection", "1.83.0").check_errors(
        r#"
        static MY_STATIC: i32 = 0;
        const S: &i32 = &MY_STATIC;
        const X: i32 = MY_STATIC + 1;
        const fn get() -> i32 { MY_STATIC }
    "#,
    );
}

#[test]
fn const_cannot_refer_to_static_before_1_83() {
    inspection("RsConstReferStaticInspection", "1.82.0").check_errors(
        r#"
        static MY_STATIC: i32 = 0;
        const S: &i32 = &<error descr="Const `S` cannot refer to static `MY_STATIC` [E0013]">MY_STATIC</error>;
    "#,
    );
}

#[test]
fn mutable_references_in_const_fn() {
    annotator("RsErrorAnnotator", "1.83.0").check_errors(
        r#"
        const fn inc(x: &mut i32) { *x += 1; }
        const fn swap(a: &mut i32, b: &mut i32) {
            let t = *a;
            *a = *b;
            *b = t;
        }
        const ZERO: i32 = {
            let mut x = 0;
            let r = &mut x;
            *r += 0;
            x
        };
    "#,
    );
}

#[test]
fn inferred_array_length() {
    typification().test_expr(
        r#"
        fn main() {
            let bytes: [u8; _] = [1, 2, 3, 4];
            bytes;
          //^ [u8; 4]
        }
    "#,
    );
}

#[test]
fn inferred_array_length_has_no_errors() {
    annotator("RsErrorAnnotator", "1.89.0").check_errors(
        r#"
        fn foo<const N: usize>() -> [u8; N] { [0; N] }
        fn main() {
            let bytes: [u8; _] = [1, 2, 3, 4];
            let _ = bytes.len();
            let _: [u8; 4] = foo::<_>();
        }
    "#,
    );
}

#[test]
fn inferred_const_generic_argument() {
    typification().test_expr(
        r#"
        fn foo<const N: usize>() -> [u8; N] { [0; N] }
        fn main() {
            let a: [u8; 4] = foo::<_>();
            let b = foo::<_>();
            let c: [u8; 3] = b;
            b;
          //^ [u8; 3]
        }
    "#,
    );
}

#[test]
fn inferred_const_generic_argument_in_type() {
    typification().test_expr(
        r#"
        struct Buf<const N: usize>([u8; N]);
        fn main() {
            let b: Buf<_> = Buf([1, 2]);
            b;
          //^ Buf<2>
        }
    "#,
    );
}

#[test]
fn inferred_array_length_type_check() {
    inspection("RsTypeCheckInspection", "1.89.0").check_errors(
        r#"
        fn main() {
            let bytes: [u8; _] = [1, 2, 3, 4];
            let _: [u8; 4] = bytes;
            let _: [u8; 3] = <error descr="mismatched types [E0308]expected `[u8; 3]`, found `[u8; 4]`">bytes</error>;
        }
    "#,
    );
}
