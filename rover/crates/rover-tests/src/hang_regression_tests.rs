//! Regression tests for the inputs that used to make the analysis hang or deadlock: type-level
//! arithmetic in impl signatures, impls whose where clauses branch or form cycles, deeply nested
//! array and `vec![]` literals, unclosed quotes before large macro calls, and writes racing a
//! `CrateDefMap` update.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use rover_base::cancel::{CancellationSource, Cancelled, with_cancellation_token};
use rover_base::experiments::RsExperiments;
use rover_base::openapiext::set_unit_test_mode;
use rover_core::resolve2::{
    DefMapServiceExt, force_rebuild_def_map_for_all_crates, get_all_def_maps,
};
use rover_core::types::infer::TypeInferenceMarks;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::fixture::{RsTestBase, TestFixture};
use rover_test_harness::harness::{RsInspectionsTestBase, RsTypificationTestBase};
use rover_test_harness::hooks::expect_hook;

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

/// The time an operation may take in an optimized build.
const BUDGET: Duration = Duration::from_millis(200);

/// How much slower unoptimized test builds (and a loaded machine) may be. The regressions these
/// tests guard against take minutes, so the bound only has to separate that from linear time.
const UNOPTIMIZED_SLOWDOWN: u32 = 100;

#[track_caller]
fn assert_fast(what: &str, elapsed: Duration) {
    let budget = if cfg!(debug_assertions) {
        BUDGET * UNOPTIMIZED_SLOWDOWN
    } else {
        BUDGET
    };
    assert!(
        elapsed <= budget,
        "{what} took {elapsed:?}, more than {budget:?}"
    );
}

/// Loads the standard library shared by all fixtures, so that it isn't counted as the time of
/// the analysis under test.
fn warm_up_stdlib() {
    RsTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .skip_test_wrapping()
        .run(|f| {
            f.inline_main("fn main() {}");
        });
}

#[track_caller]
fn timed<R>(what: &str, f: impl FnOnce() -> R) -> R {
    let start = Instant::now();
    let result = f();
    assert_fast(what, start.elapsed());
    result
}

/// The core of `typenum`: binary unsigned integers with arithmetic implemented by impls that
/// recurse on the bits, the way `p256` and `generic-array` use it.
const TYPENUM: &str = r#"
    use std::ops::{Add, Mul};
    pub trait Bit {}
    pub trait Unsigned {}
    pub struct B0;
    pub struct B1;
    impl Bit for B0 {}
    impl Bit for B1 {}
    pub struct UTerm;
    pub struct UInt<U, B> { msb: U, lsb: B }
    impl Unsigned for UTerm {}
    impl<U: Unsigned, B: Bit> Unsigned for UInt<U, B> {}
    pub type Sum<A, B> = <A as Add<B>>::Output;
    pub type Prod<A, B> = <A as Mul<B>>::Output;
    pub type Add1<A> = <A as Add<B1>>::Output;
    impl Add<B0> for UTerm { type Output = UTerm; fn add(self, _: B0) -> Self::Output { loop {} } }
    impl Add<B1> for UTerm { type Output = UInt<UTerm, B1>; fn add(self, _: B1) -> Self::Output { loop {} } }
    impl<U: Unsigned, B: Bit> Add<B0> for UInt<U, B> { type Output = Self; fn add(self, _: B0) -> Self::Output { loop {} } }
    impl<U: Unsigned> Add<B1> for UInt<U, B0> { type Output = UInt<U, B1>; fn add(self, _: B1) -> Self::Output { loop {} } }
    impl<U: Unsigned> Add<B1> for UInt<U, B1> where U: Add<B1>, Add1<U>: Unsigned {
        type Output = UInt<Add1<U>, B0>;
        fn add(self, _: B1) -> Self::Output { loop {} }
    }
    impl<U: Unsigned> Add<U> for UTerm { type Output = U; fn add(self, _: U) -> Self::Output { loop {} } }
    impl<U: Unsigned, B: Bit> Add<UTerm> for UInt<U, B> { type Output = Self; fn add(self, _: UTerm) -> Self::Output { loop {} } }
    impl<Ul: Unsigned, Ur: Unsigned> Add<UInt<Ur, B0>> for UInt<Ul, B0> where Ul: Add<Ur> {
        type Output = UInt<Sum<Ul, Ur>, B0>;
        fn add(self, _: UInt<Ur, B0>) -> Self::Output { loop {} }
    }
    impl<Ul: Unsigned, Ur: Unsigned> Add<UInt<Ur, B1>> for UInt<Ul, B0> where Ul: Add<Ur> {
        type Output = UInt<Sum<Ul, Ur>, B1>;
        fn add(self, _: UInt<Ur, B1>) -> Self::Output { loop {} }
    }
    impl<Ul: Unsigned, Ur: Unsigned> Add<UInt<Ur, B0>> for UInt<Ul, B1> where Ul: Add<Ur> {
        type Output = UInt<Sum<Ul, Ur>, B1>;
        fn add(self, _: UInt<Ur, B0>) -> Self::Output { loop {} }
    }
    impl<Ul: Unsigned, Ur: Unsigned> Add<UInt<Ur, B1>> for UInt<Ul, B1> where Ul: Add<Ur>, Sum<Ul, Ur>: Add<B1> {
        type Output = UInt<Add1<Sum<Ul, Ur>>, B0>;
        fn add(self, _: UInt<Ur, B1>) -> Self::Output { loop {} }
    }
    impl<B: Bit> Mul<B> for UTerm { type Output = UTerm; fn mul(self, _: B) -> Self::Output { loop {} } }
    impl<U: Unsigned, B: Bit> Mul<UTerm> for UInt<U, B> { type Output = UTerm; fn mul(self, _: UTerm) -> Self::Output { loop {} } }
    impl<Ul: Unsigned, B: Bit, Ur: Unsigned> Mul<UInt<Ur, B>> for UInt<Ul, B0> where Ul: Mul<UInt<Ur, B>> {
        type Output = UInt<Prod<Ul, UInt<Ur, B>>, B0>;
        fn mul(self, _: UInt<Ur, B>) -> Self::Output { loop {} }
    }
    impl<Ul: Unsigned, B: Bit, Ur: Unsigned> Mul<UInt<Ur, B>> for UInt<Ul, B1>
        where Ul: Mul<UInt<Ur, B>>, UInt<Prod<Ul, UInt<Ur, B>>, B0>: Add<UInt<Ur, B>>
    {
        type Output = Sum<UInt<Prod<Ul, UInt<Ur, B>>, B0>, UInt<Ur, B>>;
        fn mul(self, _: UInt<Ur, B>) -> Self::Output { loop {} }
    }
    pub type U1 = UInt<UTerm, B1>;
    pub type U3 = UInt<U1, B1>;
    pub type U7 = UInt<U3, B1>;
    pub type U15 = UInt<U7, B1>;
    pub type U31 = UInt<U15, B1>;
    pub type U2 = UInt<U1, B0>;
    pub type U4 = UInt<U2, B0>;
    pub type U8 = UInt<U4, B0>;
    pub type U16 = UInt<U8, B0>;
    pub type U32 = UInt<U16, B0>;
"#;

/// `n` as a `typenum` type.
fn typenum(n: u32) -> String {
    format!("{n:b}")
        .chars()
        .fold("UTerm".to_owned(), |msb, bit| {
            format!("UInt<{msb}, B{bit}>")
        })
}

fn typification() -> RsTypificationTestBase {
    warm_up_stdlib();
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .skip_test_wrapping()
}

#[test]
fn typenum_type_arithmetic() {
    let code = format!(
        "{TYPENUM}
        fn main() {{
            let product: Prod<Sum<U31, U32>, Sum<U15, U31>> = loop {{}};
            product;
        }} //^ {}
        ",
        typenum((31 + 32) * (15 + 31))
    );
    let typification = typification();
    timed("typenum type arithmetic", || typification.test_expr(&code));
}

#[test]
fn typenum_value_arithmetic() {
    let code = format!(
        "{TYPENUM}
        fn main() {{
            let a: U31 = loop {{}};
            let b: U32 = loop {{}};
            let c = <U31 as Mul<U32>>::mul(a, b);
            c;
        }} //^ {}
        ",
        typenum(31 * 32)
    );
    let typification = typification();
    timed("typenum value arithmetic", || typification.test_expr(&code));
}

#[test]
fn const_generic_impls_are_filtered_by_value() {
    let impls: String = (0..64)
        .map(|n| {
            format!(
                "impl Len for Array<{n}> {{ type Next = Array<{}>; }}\n",
                n + 1
            )
        })
        .collect();
    let code = format!(
        "
        struct Array<const N: usize>;
        trait Len {{ type Next; }}
        {impls}
        fn main() {{
            let a: <<<Array<7> as Len>::Next as Len>::Next as Len>::Next = Array;
            a;
        }} //^ Array<10>
        "
    );
    let typification = typification();
    timed("const generic impl selection", || {
        typification.test_expr(&code)
    });
}

#[test]
fn overlapping_impls_with_growing_where_clauses() {
    timed("overlapping impls", || {
        RsTypificationTestBase::new()
            .hooks(engine())
            .check_testmark_hit(&TypeInferenceMarks::TRAIT_SELECTION_OVERFLOW)
            .test_expr(
                r#"
            trait Tr<X> {}
            struct S<T>(T);
            struct A;
            struct B;
            impl<T> Tr<A> for S<T> where S<(T, A)>: Tr<A> {}
            impl<T> Tr<A> for S<T> where S<(T, B)>: Tr<A> {}
            fn foo<X: Tr<A>>(_: X) -> u8 { 0 }
            fn main() {
                let a = foo(S(1));
                a;
            } //^ u8
            "#,
            )
    });
}

#[test]
fn impls_with_cyclic_where_clauses() {
    timed("cyclic impls", || {
        RsTypificationTestBase::new().hooks(engine()).test_expr(
            r#"
            trait Tr<X> {}
            struct S<T>(T);
            struct A;
            struct B;
            impl<T> Tr<A> for S<T> where S<T>: Tr<B> {}
            impl<T> Tr<A> for S<T> where T: Copy, S<T>: Tr<B> {}
            impl<T> Tr<B> for S<T> where S<T>: Tr<A> {}
            impl<T> Tr<B> for S<T> where T: Clone, S<T>: Tr<A> {}
            fn foo<X: Tr<A>>(_: X) -> u8 { 0 }
            fn main() {
                let a = foo(S(1));
                a;
            } //^ u8
            "#,
        )
    });
}

fn nested(depth: usize, leaf: &str, wrap: impl Fn(&str) -> String) -> String {
    (0..depth).fold(leaf.to_owned(), |inner, _| wrap(&inner))
}

#[test]
fn deeply_nested_vec_macros() {
    let expr = nested(10, "1", |inner| {
        format!("vec![{inner}, Vec::new(), vec![]]")
    });
    let ty = nested(10, "i32", |inner| format!("Vec<{inner}, Global>"));
    let code = format!(
        "
        fn main() {{
            let a = {expr};
            a;
        }} //^ {ty}
        "
    );
    let typification = typification();
    timed("nested vec! inference", || typification.test_expr(&code));
}

fn mir_borrow_checker() -> RsInspectionsTestBase {
    warm_up_stdlib();
    RsInspectionsTestBase::with_inspection("RsBorrowCheckerInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .experimental_feature(RsExperiments::MIR_MOVE_ANALYSIS, true)
        .experimental_feature(RsExperiments::MIR_BORROW_CHECK, true)
        .skip_test_wrapping()
}

#[test]
fn deeply_nested_array_literals_in_mir() {
    let wide = nested(12, "1", |inner| format!("[{inner}, {inner}]"));
    let deep = nested(10, "String::new()", |inner| format!("[{inner}, {inner}]"));
    let deep_vec = nested(10, "String::new()", |inner| format!("vec![{inner}]"));
    let code = format!(
        "
        fn main() {{
            let wide = {wide};
            let deep = {deep};
            let moved = deep;
            let deep_vec = {deep_vec};
        }}
        "
    );
    let borrow_checker = mir_borrow_checker();
    timed("nested array MIR", || borrow_checker.check_by_text(&code));
}

#[test]
fn type_inference_unwinds_on_cancellation() {
    let code = format!(
        "{TYPENUM}
        fn main() {{
            let a: U31 = loop {{}};
            let b: U32 = loop {{}};
            let c = <Prod<U31, U32> as Mul<Sum<U31, U32>>>::mul(<U31 as Mul<U32>>::mul(a, b), <U31 as Add<U32>>::add(a, b));
        }}
        "
    );
    warm_up_stdlib();
    RsTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .skip_test_wrapping()
        .run(|f| {
            f.inline_main(&code);
            let (db, file, hooks) = (f.db().clone(), f.file_id(), f.hooks().clone());
            let source = CancellationSource::new();
            source.cancel();
            let result = timed("cancelled inference", || {
                Cancelled::catch(std::panic::AssertUnwindSafe(|| {
                    with_cancellation_token(source.token(), || hooks.inference_errors(&db, file))
                }))
            });
            assert!(result.is_err(), "inference must unwind on cancellation");
            let errors = expect_hook(hooks.inference_errors(&db, file));
            assert!(errors.is_empty(), "{errors:?}");
        });
}

/// A file whose `main` has an unclosed literal (opened by `prefix`) before a 1000-line
/// `lazy_static!` block full of string literals and escapes.
fn unclosed_literal_before_lazy_static(prefix: &str) -> String {
    let mut text = format!("fn main() {{\n    let s = {prefix}<caret>;\n}}\n\nlazy_static! {{\n");
    for i in 0..1000 {
        text.push_str(&format!(
            "    static ref ITEM_{i}: HashMap<&'static str, Regex> = \
             [(\"key\\t{i}\\n\", Regex::new(r\"^\\d+{{{i}}}$\").unwrap())].into_iter().collect();\n"
        ));
    }
    text.push_str("}\n");
    text
}

fn type_in_large_file(prefix: &str, typed: &str, check: impl Fn(&TestFixture)) {
    let text = unclosed_literal_before_lazy_static(prefix);
    RsTestBase::new()
        .hooks(engine())
        .skip_test_wrapping()
        .run(|f| {
            f.configure_by_text(&text);
            let hooks = f.hooks().clone();
            timed(&format!("typing {typed:?} after {prefix:?}"), || {
                f.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, typed)))
            });
            check(f);
            let (db, file) = (f.db().clone(), f.file_id());
            let request = f.highlight_request();
            timed("highlighting", || {
                expect_hook(hooks.highlight(&db, file, &request))
            });
            timed("reformatting", || {
                f.with_editor(|db, editor| expect_hook(hooks.reformat(db, editor, None)))
            });
        });
}

fn assert_typed(expected_line: &'static str) -> impl Fn(&TestFixture) {
    move |f| {
        let text = f.editor().text();
        assert!(
            text.lines().nth(1) == Some(expected_line),
            "unexpected line: {:?}",
            text.lines().nth(1)
        );
    }
}

#[test]
fn typing_quote_before_large_lazy_static() {
    type_in_large_file("", "\"", |f| {
        assert!(
            f.editor()
                .text()
                .lines()
                .nth(1)
                .unwrap()
                .starts_with("    let s = \"")
        );
    });
}

#[test]
fn typing_escape_in_unclosed_literal_before_large_lazy_static() {
    type_in_large_file("\"", "\\", assert_typed("    let s = \"\\;"));
}

#[test]
fn typing_char_in_unclosed_literal_before_large_lazy_static() {
    type_in_large_file("\"", "a", assert_typed("    let s = \"a;"));
}

#[test]
fn typing_char_in_unclosed_char_literal_before_large_lazy_static() {
    type_in_large_file("'", "a", assert_typed("    let s = 'a;"));
}

#[test]
fn closing_unclosed_literal_before_large_lazy_static() {
    type_in_large_file("\"abc", "\"", assert_typed("    let s = \"abc\";"));
}

#[test]
fn enter_in_unclosed_literal_before_large_lazy_static() {
    type_in_large_file("\"abc", "\n", |f| {
        assert_eq!(f.editor().text().lines().nth(1), Some("    let s = \"abc"));
    });
}

#[test]
fn write_cancels_def_map_update_without_deadlock() {
    warm_up_stdlib();
    RsTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .skip_test_wrapping()
        .run(|f| {
            f.inline_main("fn main() {}");
            let db = f.db().clone();
            let service = db.def_map_service();
            let started = Arc::new(AtomicBool::new(false));

            let reader = thread::spawn({
                let db = db.clone();
                let started = started.clone();
                move || {
                    let snapshot = db.snapshot();
                    let result = snapshot.run(|snapshot| {
                        started.store(true, Ordering::SeqCst);
                        force_rebuild_def_map_for_all_crates(snapshot.db(), true);
                    });
                    (result, Instant::now())
                }
            });
            while !reader.is_finished()
                && (!started.load(Ordering::SeqCst) || !service.def_maps_build_lock.is_locked())
            {
                thread::yield_now();
            }
            // Let the update reach the parallel building of the def maps
            thread::sleep(Duration::from_millis(50));

            let write_start = Instant::now();
            f.write_file("src/main.rs", "fn main() { let _ = 1; }");
            let (result, reader_end) = reader.join().expect("the reader must not panic");
            if reader_end > write_start {
                assert_eq!(result, Err(Cancelled));
                assert_fast("cancelling a def map update", reader_end - write_start);
            }
            assert!(!service.def_maps_build_lock.is_locked());
            assert!(!get_all_def_maps(&db).is_empty());
        });
}
