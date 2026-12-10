//! Regression tests for the language features and ABIs stabilized in Rust 1.72 and later, and for
//! the builtin attributes added since the intellij-rust snapshot of `compiler-info`.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_cargo::project::workspace::Edition;
use rover_test_harness::harness::RsAnnotatorTestBase;

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn annotator(annotator: &str, rustc_version: &str) -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&[annotator])
        .hooks(engine())
        .edition(Edition::Edition2024)
        .mock_rustc_version(rustc_version)
}

fn error_annotator(rustc_version: &str) -> RsAnnotatorTestBase {
    annotator("RsErrorAnnotator", rustc_version)
}

const STABILIZED_SYNTAX: &str = r#"
    trait Animal {
        fn name(&self) -> impl Into<String>;
        async fn feed(&self);
    }
    trait Super {}
    trait Sub: Super {}
    fn upcast(x: &dyn Sub) -> &dyn Super { x }
    fn bounds<T: Iterator<Item: Copy>>(t: T) -> impl Sized + use<T> { t }
    fn infer() -> [u8; 4] { [0; _] }
    unsafe extern "C" {
        pub safe fn abs(x: i32) -> i32;
    }
    #[unsafe(no_mangle)]
    #[expect(unused_variables)]
    #[cfg(true)]
    pub extern "C" fn exported() {}
    #[diagnostic::on_unimplemented(message = "custom")]
    trait MyTrait {}
    macro_rules! m { ($e:expr_2021) => { $e }; }
    fn foo(x: Option<i32>, y: u8) {
        let s = c"hello";
        const X: usize = const { 1 + 2 };
        let mut v = 0;
        let r = &raw const v;
        let m = &raw mut v;
        if let Some(_) = x && let Some(_) = x {};
        match y {
            0..5 => {}
            _ => {}
        }
        match x {
            Some(z) if let Some(_) = x => {}
            _ => {}
        }
        let c = async || {};
        static S: i32 = 0;
        const R: &i32 = &S;
    }
"#;

#[test]
fn language_features_are_stable_on_rust_1_99() {
    error_annotator("1.99.0").check_errors(STABILIZED_SYNTAX);
}

#[test]
fn c_str_literals_are_unstable_before_rust_1_77() {
    error_annotator("1.76.0").check_errors(
        r#"
        fn foo() {
            let s = <error descr="`c\"..\"` literals is experimental [E0658]">c"hello"</error>;
        }
    "#,
    );
}

#[test]
fn c_str_literals_are_stable_since_rust_1_77() {
    error_annotator("1.77.0").check_errors(
        r#"
        fn foo() {
            let s = c"hello";
        }
    "#,
    );
}

#[test]
fn inline_const_is_unstable_before_rust_1_79() {
    error_annotator("1.78.0").check_errors(
        r#"
        const X: usize = <error descr="inline const is experimental [E0658]">const</error> { 1 + 2 };
    "#,
    );
}

#[test]
fn inline_const_is_stable_since_rust_1_79() {
    error_annotator("1.79.0").check_errors(
        r#"
        const X: usize = const { 1 + 2 };
    "#,
    );
}

#[test]
fn raw_ref_op_is_unstable_before_rust_1_82() {
    error_annotator("1.81.0").check_errors(
        r#"
        fn foo() {
            let v = 0;
            let r = &<error descr="`raw address of` syntax is experimental [E0658]">raw</error> const v;
        }
    "#,
    );
}

#[test]
fn raw_ref_op_is_stable_since_rust_1_82() {
    error_annotator("1.82.0").check_errors(
        r#"
        fn foo() {
            let v = 0;
            let r = &raw const v;
        }
    "#,
    );
}

#[test]
fn return_position_impl_trait_in_trait_is_unstable_before_rust_1_75() {
    error_annotator("1.74.0").check_errors(
        r#"
        trait Animal {
            fn name(&self) -> <error descr="`impl Trait` not allowed outside of function and inherent method return types [E0562]">impl Into<String></error>;
        }
    "#,
    );
}

#[test]
fn return_position_impl_trait_in_trait_is_stable_since_rust_1_75() {
    error_annotator("1.75.0").check_errors(
        r#"
        trait Animal {
            fn name(&self) -> impl Into<String>;
        }
    "#,
    );
}

#[test]
fn if_let_guard_is_unstable_before_rust_1_95() {
    error_annotator("1.94.0").check_errors(
        r#"
        fn foo(x: Option<i32>) {
            match x {
                Some(z) if <error descr="if let guard is experimental [E0658]">let</error> Some(_) = x => {}
                _ => {}
            }
        }
    "#,
    );
}

#[test]
fn unstable_features_can_be_enabled_on_nightly() {
    error_annotator("1.76.0-nightly").check_errors(
        r#"
        #![feature(c_str_literals)]
        fn foo() {
            let s = c"hello";
        }
    "#,
    );
}

#[test]
fn c_variadic_is_unstable_before_rust_1_99() {
    annotator("RsSyntaxErrorsAnnotator", "1.98.0").check_errors(
        r#"
        unsafe extern "C" fn foo(x: u8, <error descr="C-variadic functions is experimental [E0658]">...</error>) {}
    "#,
    );
}

#[test]
fn c_variadic_is_stable_since_rust_1_99() {
    annotator("RsSyntaxErrorsAnnotator", "1.99.0").check_errors(
        r#"
        unsafe extern "C" fn foo(x: u8, ...) {}
    "#,
    );
}

#[test]
fn stable_abis_on_rust_1_99() {
    error_annotator("1.99.0").check_errors(
        r#"
        extern "C-unwind" fn a() {}
        extern "efiapi" fn b() {}
        extern "system-unwind" fn c() {}
        extern "thiscall" fn d() {}
        extern "stdcall-unwind" fn e() {}
        extern "sysv64-unwind" fn f() {}
        extern "win64-unwind" fn g() {}
        extern "aapcs-unwind" fn h() {}
        extern "cdecl-unwind" fn i() {}
        extern "fastcall-unwind" fn j() {}
    "#,
    );
}

#[test]
fn unwind_abis_are_unstable_before_rust_1_81() {
    error_annotator("1.80.0").check_errors(
        r#"
        extern <error descr="C-unwind ABI is experimental [E0658]">"C-unwind"</error> fn a() {}
        extern <error descr="system-unwind ABI is experimental [E0658]">"system-unwind"</error> fn b() {}
        extern "efiapi" fn c() {}
    "#,
    );
}

#[test]
fn unstable_abis_on_rust_1_99() {
    error_annotator("1.99.0").check_errors(
        r#"
        extern <error descr="vectorcall ABI is experimental [E0658]">"vectorcall"</error> fn a() {}
        extern <error descr="rust-cold ABI is experimental [E0658]">"rust-cold"</error> fn b() {}
        extern <error descr="riscv-interrupt-m ABI is experimental [E0658]">"riscv-interrupt-m"</error> fn c() {}
    "#,
    );
}

#[test]
fn platform_intrinsic_abi_is_invalid() {
    error_annotator("1.99.0").check_errors(
        r#"
        extern <error descr="Invalid ABI: found platform-intrinsic [E0703]">"platform-intrinsic"</error> fn a() {}
    "#,
    );
}

#[test]
fn platform_intrinsic_abi_is_experimental_before_rust_1_78() {
    error_annotator("1.77.0").check_errors(
        r#"
        extern <error descr="platform-intrinsic ABI is experimental [E0658]">"platform-intrinsic"</error> fn a() {}
    "#,
    );
}

#[test]
fn removed_abi_is_invalid() {
    error_annotator("1.99.0").check_errors(
        r#"
        extern <error descr="Invalid ABI: found wasm [E0703]">"wasm"</error> fn a() {}
    "#,
    );
}

#[test]
fn new_builtin_attributes() {
    annotator("RsAttrErrorAnnotator", "1.99.0").check_errors(
        r#"
        #[diagnostic::on_unimplemented(message = "custom")]
        trait MyTrait {}

        #[expect(unused_variables)]
        #[unsafe(no_mangle)]
        #[coverage(off)]
        #[collapse_debuginfo(yes)]
        pub extern "C" fn foo() {}
    "#,
    );
}

#[test]
fn yield_is_gated_by_coroutines_since_rust_1_75() {
    error_annotator("1.99.0-nightly").check_errors(
        r#"
        #![feature(coroutines)]
        fn main() {
            let mut coroutine = #[coroutine] || {
                yield 1;
                return "foo"
            };
        }
    "#,
    );
}

#[test]
fn yield_is_experimental_on_stable() {
    error_annotator("1.99.0").check_errors(
        r#"
        fn main() {
            let mut coroutine = || {
                <error descr="`yield` syntax is experimental [E0658]">yield</error> 1;
                return "foo"
            };
        }
    "#,
    );
}
