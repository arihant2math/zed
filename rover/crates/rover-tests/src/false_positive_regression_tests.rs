//! Regression tests for long-standing false-positive diagnostics: `join` of slices and
//! collections, `Debug` of `Arc<Mutex<T>>`, exhaustive integer range matches, moves in
//! `tokio::select!` and `map_err` chains, `Copy` and struct literals of macro-generated generic
//! wrappers, calls of `Box<dyn Fn(..) + Send>` and `Vec<fn()>` coercions.

use std::sync::Arc;

use rover_base::experiments::RsExperiments;
use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    HighlightFlags, RsAnnotatorTestBase, RsInspectionsTestBase, RsTypificationTestBase,
};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn inspection(name: &str) -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection(name)
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn type_check() -> RsInspectionsTestBase {
    inspection("RsTypeCheckInspection")
}

fn match_check() -> RsInspectionsTestBase {
    inspection("RsNonExhaustiveMatchInspection")
}

fn unreachable_patterns() -> RsInspectionsTestBase {
    inspection("RsUnreachablePatternsInspection")
}

fn borrow_check(mir_move_analysis: bool) -> RsInspectionsTestBase {
    inspection("RsBorrowCheckerInspection")
        .experimental_feature(RsExperiments::MIR_MOVE_ANALYSIS, mir_move_analysis)
}

fn annotator(name: &str) -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&[name])
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn check_format_errors(code: &str) {
    annotator("RsFormatMacroAnnotator").check_by_text_with(
        code,
        HighlightFlags {
            ignore_extra_highlighting: true,
            ..HighlightFlags::ERRORS
        },
    );
}

fn check_borrows(code: &str) {
    borrow_check(false).check_by_text(code);
    borrow_check(true).check_by_text(code);
}

const JOIN: &str = r#"
    fn demo(b: u8, parts: &[&str], owned: Vec<String>, nested: Vec<Vec<i32>>) -> String {
        let _ = match b { 0..=127 => true, 128..=255 => false };
        let _: String = owned.join("-");
        let _: String = owned.concat();
        let _: Vec<i32> = nested.join(&0);
        let _: Vec<i32> = nested.join(&[1, 2][..]);
        let _: Vec<i32> = nested.concat();
        let _: String = ["a", "b"].join("");
        parts.join(", ")
    }
"#;

#[test]
fn join_of_str_slice() {
    typification().test_expr(
        r#"
        fn demo(parts: &[&str]) {
            let s = parts.join(", ");
            s;
        } //^ String
    "#,
    );
}

#[test]
fn join_of_string_vec() {
    typification().test_expr(
        r#"
        fn demo(parts: Vec<String>) {
            let s = parts.join(", ");
            s;
        } //^ String
    "#,
    );
}

#[test]
fn join_of_nested_vec() {
    typification().test_expr(
        r#"
        fn demo(parts: Vec<Vec<u16>>) {
            let s = parts.join(&0);
            s;
        } //^ Vec<u16, Global>
    "#,
    );
}

#[test]
fn join_of_collection_with_semigroup_bounds() {
    typification().test_expr(
        r#"
        use std::ops::AddAssign;
        pub trait Semigroup<Rhs: ?Sized = Self>: Clone + 'static {
            fn plus_equals(&mut self, rhs: &Rhs);
        }
        impl<T: Clone + 'static + for<'a> AddAssign<&'a T>> Semigroup for T {
            fn plus_equals(&mut self, rhs: &T) { *self += rhs }
        }
        pub trait Multiply<Rhs = Self> { type Output; }
        impl Multiply<isize> for isize { type Output = isize; }
        #[derive(Clone)]
        pub struct Collection<G, D, R = isize> { g: G, d: D, r: R }
        pub trait Join<G, K, V, R> {
            fn join<V2, R2>(self, other: Collection<G, (K, V2), R2>)
                -> Collection<G, (K, (V, V2)), <R as Multiply<R2>>::Output>
                where R: Multiply<R2>, R2: Semigroup, <R as Multiply<R2>>::Output: Semigroup;
        }
        impl<G, K, V, R: Semigroup> Join<G, K, V, R> for Collection<G, (K, V), R> {
            fn join<V2, R2>(self, other: Collection<G, (K, V2), R2>)
                -> Collection<G, (K, (V, V2)), <R as Multiply<R2>>::Output>
                where R: Multiply<R2>, R2: Semigroup, <R as Multiply<R2>>::Output: Semigroup
            { unimplemented!() }
        }
        fn main(c: Collection<u8, (u32, u32), isize>) {
            let joined = c.clone().join(c);
            joined;
        } //^ Collection<u8, (u32, (u32, u32)), isize>
    "#,
    );
}

#[test]
fn join_has_no_type_errors() {
    type_check().check_by_text(JOIN);
    annotator("RsErrorAnnotator").check_by_text(JOIN);
}

#[test]
fn join_has_no_match_errors() {
    match_check().check_by_text(JOIN);
}

#[test]
fn debug_of_arc_mutex() {
    check_format_errors(
        r#"
        use std::fmt::Debug;
        use std::sync::{Arc, Mutex, RwLock};
        #[derive(Debug)]
        struct State { count: u32 }
        fn concrete(a: Arc<Mutex<State>>, b: Arc<RwLock<Vec<i32>>>, c: std::rc::Rc<std::cell::RefCell<u8>>) {
            println!("{:?} {:?} {:#?}", a, b, c);
        }
        fn generic<T: Debug>(a: Arc<Mutex<T>>, b: &Mutex<Box<T>>) {
            println!("{:?} {a:?} {:?}", a, b);
        }
        fn unsized_(a: Arc<Mutex<[u8]>>, b: Arc<Mutex<dyn Debug>>) {
            println!("{:?} {:?}", a, b);
        }
    "#,
    );
}

#[test]
fn debug_of_arc_mutex_without_debug_inner() {
    check_format_errors(
        r#"
        use std::sync::{Arc, Mutex};
        struct NoDebug;
        fn main(a: Arc<Mutex<NoDebug>>) {
            println!("{:?}", <error descr="`Arc<Mutex<NoDebug>>` doesn't implement `Debug` (required by {:?}) [E0277]">a</error>);
        }
    "#,
    );
}

#[test]
fn derive_of_other_debug_with_non_debug_field() {
    annotator("RsErrorAnnotator").check_by_text(
        r#"
        use std::sync::{Arc, Mutex};
        mod derive_more { pub use std::fmt::Debug; }
        #[derive(derive_more::Debug)]
        struct Wrapper { value: Arc<Mutex<NotDebug>> }
        #[derive(Debug)]
        struct Other { value: Arc<Mutex<u8>> }
        struct NotDebug;
    "#,
    );
}

#[test]
fn exhaustive_integer_ranges() {
    match_check().check_by_text(
        r#"
        fn main(b: u8, c: i8, d: u16, e: bool, f: i64) {
            match b { 0..=127 => {}, 128..=255 => {} }
            match b { 0 => {}, 1..=254 => {}, u8::MAX => {} }
            match b { 0..128 => {}, 128..=255 => {} }
            match b { 0..=100 | 101..=200 => {}, 201.. => {} }
            match b { ..=9 => {}, 10..=255 => {} }
            match (b, e) { (0..=127, _) => {}, (128..=255, true) => {}, (128..=255, false) => {} }
            match (e, b) { (true, 0..=99) => {}, (_, 100..=255) => {}, (false, 0..=99) => {} }
            match c { -128..=0 => {}, 1..=127 => {} }
            match d { 0..=0x7fff => {}, 0x8000..=0xffff => {} }
            match f { i64::MIN..=-1 => {}, 0 => {}, 1..=i64::MAX => {} }
            match b as char { '\0'..='\u{7f}' => {}, '\u{80}'..='\u{D7FF}' | '\u{E000}'..='\u{10FFFF}' => {} }
            match Some(b) { Some(0..=9) => {}, Some(10..) => {}, None => {} }
        }
    "#,
    );
}

#[test]
fn exhaustive_byte_match() {
    let arms: String = (0..=0xFFu32)
        .map(|byte| format!("            0x{byte:02X} => {byte},\n"))
        .collect();
    match_check().check_by_text(&format!(
        "fn marker(n: u8) -> u32 {{\n        match n {{\n{arms}        }}\n    }}"
    ));
}

#[test]
fn non_exhaustive_integer_ranges() {
    match_check().check_by_text(
        r#"
        fn main(b: u8, c: i8, e: bool) {
            <error descr="Match must be exhaustive [E0004]">match</error> b { 0..=127 => {}, 129..=255 => {} }
            <error descr="Match must be exhaustive [E0004]">match</error> b { 0..=127 => {}, 128..255 => {} }
            <error descr="Match must be exhaustive [E0004]">match</error> c { 0..=127 => {} }
            <error descr="Match must be exhaustive [E0004]">match</error> (b, e) { (0..=127, _) => {}, (128..=255, true) => {} }
            <error descr="Match must be exhaustive [E0004]">match</error> b as char { '\0'..='\u{D7FF}' => {} }
        }
    "#,
    );
}

#[test]
fn non_exhaustive_integer_match_fix() {
    match_check().check_fix_by_text(
        "Add remaining patterns",
        r#"
        fn main(b: u8) {
            <error descr="Match must be exhaustive [E0004]">match/*caret*/</error> b {
                0..=9 => {}
                20..=29 => {}
            }
        }
    "#,
        r#"
        fn main(b: u8) {
            match b {
                0..=9 => {}
                20..=29 => {}
                _ => {}
            }
        }
    "#,
    );
}

#[test]
fn unreachable_integer_ranges() {
    unreachable_patterns().check_by_text(
        r#"
        fn main(b: u8) {
            match b {
                0..=5 => {}
                6..=10 => {}
                <warning descr="Unreachable pattern">0..=10</warning> => {}
                3..=12 => {}
                _ => {}
            }
            match b {
                0..=127 => {}
                128..=255 => {}
                <warning descr="Unreachable pattern">_</warning> => {}
            }
        }
    "#,
    );
}

const SELECT: &str = r#"
    mod tokio {
        #[macro_export]
        macro_rules! count {
            () => { 0 };
            (_) => { 1 };
            (_ _) => { 2 };
        }
        #[macro_export]
        macro_rules! select_variant {
            ($($p:ident)::*, () $($t:tt)*) => { $($p)::*::_0 $($t)* };
            ($($p:ident)::*, (_) $($t:tt)*) => { $($p)::*::_1 $($t)* };
        }
        #[macro_export]
        macro_rules! select {
            (@ {
                ( $($count:tt)* )
                $( ( $($skip:tt)* ) $bind:pat = $fut:expr, if $c:expr => $handle:expr, )+
                ; $else:expr
            }) => {{
                mod __tokio_select_util {
                    pub(super) enum Out<_0, _1> { _0(_0), _1(_1), Disabled }
                }
                const BRANCHES: u32 = $crate::count!( $($count)* );
                let mut output = {
                    let mut futures = ( $( $fut, )+ );
                    let futures = &mut futures;
                    $crate::tokio::poll_fn(|| {
                        for branch in 0..BRANCHES {
                            match branch {
                                $(
                                    $crate::count!( $($skip)* ) => {
                                        let ( $($skip,)* fut, .. ) = &mut *futures;
                                        let out = $crate::tokio::poll(fut);
                                        #[allow(unused_variables)]
                                        match &out {
                                            $bind => {}
                                            _ => continue,
                                        }
                                        return $crate::select_variant!(__tokio_select_util::Out, ($($skip)*))(out);
                                    }
                                )*
                                _ => unreachable!(),
                            }
                        }
                        __tokio_select_util::Out::Disabled
                    })
                };
                match output {
                    $(
                        $crate::select_variant!(__tokio_select_util::Out, ($($skip)*) ($bind)) => $handle,
                    )*
                    __tokio_select_util::Out::Disabled => $else,
                    _ => unreachable!("failed to match bind"),
                }
            }};
            (@ { $($t:tt)* } ) => {
                $crate::select!(@{ $($t)*; panic!("all branches are disabled") })
            };
            (@ { ( $($s:tt)* ) $($t:tt)* } $p:pat = $f:expr => $h:block, $($r:tt)* ) => {
                $crate::select!(@{ ($($s)* _) $($t)* ($($s)*) $p = $f, if true => $h, } $($r)*)
            };
            (@ { ( $($s:tt)* ) $($t:tt)* } $p:pat = $f:expr => $h:block $($r:tt)* ) => {
                $crate::select!(@{ ($($s)* _) $($t)* ($($s)*) $p = $f, if true => $h, } $($r)*)
            };
            (@ { ( $($s:tt)* ) $($t:tt)* } $p:pat = $f:expr => $h:expr, $($r:tt)* ) => {
                $crate::select!(@{ ($($s)* _) $($t)* ($($s)*) $p = $f, if true => $h, } $($r)*)
            };
            (@ { ( $($s:tt)* ) $($t:tt)* } $p:pat = $f:expr => $h:expr ) => {
                $crate::select!(@{ ($($s)* _) $($t)* ($($s)*) $p = $f, if true => $h, })
            };
            ( $p:pat = $($t:tt)* ) => {
                $crate::select!(@{ () } $p = $($t)*)
            };
        }
        pub fn poll_fn<T, F: FnMut() -> T>(mut f: F) -> T { f() }
        pub fn poll<F: FnMut() -> T, T>(f: &mut F) -> T { f() }
    }
"#;

#[test]
fn moves_in_select_branches() {
    check_borrows(&format!(
        "{SELECT}{}",
        r#"
        fn consume(_: String) {}
        fn tick() -> u8 { 0 }
        fn next() -> Option<Result<String, ()>> { None }
        fn run() {
            let s = String::new();
            select! {
                Some(v) = next => { consume(s); }
                _ = tick => { consume(s); }
            }
        }
        fn run_loop() {
            let s = String::new();
            loop {
                select! {
                    _ = tick => { continue; }
                    msg = next => if let Some(Ok(msg)) = msg {
                        consume(msg)
                    } else {
                        println!("{:?}", msg)
                    }
                }
            }
        }
    "#
    ));
}

/// `tokio::select!` with its proc-macro helpers left unexpanded.
fn select_without_proc_macros() -> String {
    SELECT
        .replace(
            "pub(super) enum Out<_0, _1> { _0(_0), _1(_1), Disabled }",
            "$crate::select_priv_declare_output_enum!( ( $($count)* ) );",
        )
        .replace(
            "$bind => {}",
            "$crate::select_priv_clean_pattern!($bind) => {}",
        )
}

#[test]
fn moves_in_select_branches_without_proc_macros() {
    check_borrows(&format!(
        "{}{}",
        select_without_proc_macros(),
        r#"
        fn consume(_: String) {}
        fn tick() -> u8 { 0 }
        fn next() -> Option<Result<String, ()>> { None }
        fn run_loop() {
            let s = String::new();
            loop {
                select! {
                    _ = tick => { consume(s); break; }
                    msg = next => if let Some(Ok(msg)) = msg {
                        consume(msg)
                    } else {
                        println!("{:?}", msg)
                    }
                }
            }
        }
    "#
    ));
}

#[test]
fn move_in_select_branch_then_use() {
    borrow_check(false).check_by_text(&format!(
        "{SELECT}{}",
        r#"
        fn consume(_: String) {}
        fn tick() -> u8 { 0 }
        fn run() {
            let s = String::new();
            select! {
                _ = tick => { consume(s); }
            }
            <error descr="Use of moved value">s</error>;
        }
    "#
    ));
}

#[test]
fn moves_of_closure_parameters_in_loop() {
    check_borrows(
        r#"
        pub fn print_error<E: std::fmt::Display>(input: E) -> E {
            println!("error \"{}\" occurred", input);
            input
        }
        fn run_test() -> Result<(), std::io::Error> {
            for _ in 0..2 {
                let _ = std::fs::remove_file("a.txt").map_err(|e| print_error(e))?;
            }
            let mut i = 0;
            while i < 2 {
                let _ = std::fs::remove_file("a.txt").map_err(|e| { drop(e); std::io::Error::other("x") })?;
                i += 1;
            }
            let strings = vec![String::new()];
            let _: Vec<String> = strings.into_iter().map(|(s)| { let t = s; t }).collect();
            Ok(())
        }
    "#,
    );
}

#[test]
fn move_of_closure_parameter_twice() {
    borrow_check(false).check_by_text(
        r#"
        fn main() {
            let f = |s: String| {
                drop(s);
                drop(<error descr="Use of moved value">s</error>);
            };
        }
    "#,
    );
}

#[test]
fn closure_captures_in_map_err() {
    check_borrows(
        r#"
        fn parse(s: &str) -> Result<u32, std::num::ParseIntError> { s.parse() }
        fn run(path: String, input: &str) -> Result<u32, String> {
            let n = parse(input).map_err(|e| format!("{}: {}", path, e))?;
            let m = parse(input).map_err(|e| format!("{path}: {e}"))?;
            let k = parse(input).map_err(|e| path.clone() + &e.to_string())?;
            println!("{}", path);
            drop(path);
            Ok(n + m + k)
        }
    "#,
    );
}

#[test]
fn copy_of_macro_generated_wrapper() {
    check_borrows(
        r#"
        macro_rules! define_point_vec {
            ($vec_name:ident; $($coord:ident),+; $($axis:ident),+) => {
                #[derive(Copy, Clone, Default)]
                struct $vec_name { $($coord: f32,)* }
                impl $vec_name {
                    $(
                    fn $axis() {
                        let mut result: Self = Default::default();
                        result.$coord = 1.0;
                    }
                    )*
                }
            }
        }
        define_point_vec!(Vec1; x; x_axis);
        #[derive(Copy, Clone)]
        struct Wrapper<T> { inner: T }
        fn foo(wrapper: &Wrapper<Vec1>) -> Wrapper<Vec1> { *wrapper }
    "#,
    );
}

const NALGEBRA: &str = r#"
    use std::ops::Add;
    macro_rules! wrapper {
        ($name:ident) => {
            #[repr(transparent)]
            #[derive(Debug, Clone, Copy, PartialEq)]
            pub struct $name<T> { value: T }
            impl<T> $name<T> {
                pub fn new_unchecked(value: T) -> Self { $name { value } }
                pub fn into_inner(self) -> T { self.value }
            }
        };
    }
    wrapper!(Unit);
    macro_rules! point {
        ($name:ident, $($field:ident),+) => {
            #[derive(Debug, Clone, PartialEq)]
            pub struct $name<T> { $(pub $field: T),+ }
            impl<T: Copy> Copy for $name<T> {}
            impl<T: Add<Output = T>> Add for $name<T> {
                type Output = Self;
                fn add(self, rhs: Self) -> Self { $name { $($field: self.$field + rhs.$field),+ } }
            }
        };
    }
    point!(Point3, x, y, z);
    #[derive(Debug, Clone, Copy, PartialEq)]
    pub struct Vec3 { x: f32, y: f32, z: f32 }
    pub type Point3f = Point3<f32>;
    pub type UnitVec3 = Unit<Vec3>;
"#;

#[test]
fn copy_of_macro_generated_generic_wrappers() {
    check_borrows(&format!(
        "{NALGEBRA}{}",
        r#"
        fn take<T>(_: T) {}
        fn main(u: Unit<Vec3>, p: Point3<f32>, q: Point3f, v: UnitVec3) {
            take(u);
            take(u);
            let s = p + p;
            take(p);
            take(q);
            take(q);
            let w = v;
            take(v.into_inner());
            take(w);
            take(s);
            take(s);
        }
    "#
    ));
}

#[test]
fn macro_generated_wrapper_with_non_copy_argument_is_moved() {
    borrow_check(false).check_by_text(&format!(
        "{NALGEBRA}{}",
        r#"
        fn take<T>(_: T) {}
        fn main(p: Point3<String>) {
            take(p);
            take(<error descr="Use of moved value">p</error>);
        }
    "#
    ));
}

const OPOINT: &str = r#"
    pub struct Const<const R: usize>;
    pub struct OVector<T, D> { data: T, d: D }
    pub struct OPoint<T, D> { pub coords: OVector<T, D> }
    pub type Point<T, const D: usize> = OPoint<T, Const<D>>;
    pub type Point1<T> = Point<T, 1>;
    pub type Vector1<T> = OVector<T, Const<1>>;
    impl<T> OVector<T, Const<1>> { pub fn new(x: T) -> Self { OVector { data: x, d: Const } } }
"#;

#[test]
fn struct_literal_of_generic_type_alias() {
    type_check().check_by_text(&format!(
        "{OPOINT}{}",
        r#"
        fn foo() -> Point1<i32> { Point { coords: Vector1::new(1i32) } }
        fn bar() -> Point1<i32> { Point1 { coords: Vector1::new(1) } }
        fn baz() -> OPoint<u8, Const<1>> { Point::<u8, 1> { coords: Vector1::new(1) } }
    "#
    ));
}

#[test]
fn struct_literal_of_generic_type_alias_type() {
    typification().test_expr(&format!(
        "{OPOINT}{}",
        r#"
        fn foo() {
            let p = Point { coords: Vector1::new(1i32) };
            p;
        } //^ OPoint<i32, Const<1>>
    "#
    ));
}

#[test]
fn struct_literal_of_generic_type_alias_mismatch() {
    type_check().check_by_text(&format!(
        "{OPOINT}{}",
        r#"
        fn foo() -> Point1<i32> { Point { coords: Vector1::new(<error descr="mismatched types [E0308]expected `i32`, found `u8`">1u8</error>) } }
    "#
    ));
}

const DYN_FN: &str = r#"
    use std::sync::Arc;
    type Callback = Box<dyn Fn(i32) -> i32 + Send>;
    struct Handler { cb: Box<dyn Fn(&str) -> usize + Send + Sync + 'static> }
    fn run(
        a: Box<dyn Fn(i32) -> i32 + Send>,
        b: Box<dyn FnMut(u8) + Send + Sync>,
        c: Arc<dyn Fn() -> bool + Send + Sync>,
        d: &(dyn Fn(i32) -> i32 + Sync),
        e: Callback,
        f: Box<dyn Send + Fn(i32) -> i32>,
        h: Handler,
    ) -> i32 {
        let mut b = b;
        b(1);
        let _: bool = c();
        let _: usize = (h.cb)("x");
        a(1) + d(2) + e(3) + f(4)
    }

    type A = Box<dyn 'static + Send + FnOnce()>;
    type B = Box<dyn 'static + Send + Sync + Fn(A)>;
    type C = Box<dyn 'static + Send + FnMut() -> B>;
    pub fn locking_queue() -> C {
        Box::new(|| {
            let write_mutex = std::sync::Mutex::new(());
            Box::new(move |queued_write| {
                let _lock = write_mutex.lock();
                queued_write();
            })
        })
    }

    fn same_object(a: Box<dyn Send + Fn(u8)>) -> Box<dyn Fn(u8) + Send> { a }
"#;

#[test]
fn call_of_boxed_fn_with_auto_trait() {
    type_check().check_by_text(DYN_FN);
    annotator("RsErrorAnnotator").check_by_text(DYN_FN);
}

#[test]
fn call_of_boxed_fn_with_auto_trait_has_type() {
    typification().test_expr(
        r#"
        fn run(a: Box<dyn Send + Sync + Fn(i32) -> u64>) {
            let x = a(1);
            x;
        } //^ u64
    "#,
    );
}

#[test]
fn closure_param_inferred_from_boxed_fn_with_auto_trait() {
    typification().test_expr(
        r#"
        fn main() {
            let g: Box<dyn Send + Fn(&str) -> usize> = Box::new(|s| {
                s;
              //^ &str
                s.len()
            });
        }
    "#,
    );
}

#[test]
fn closure_param_inferred_from_boxed_fn_once_with_lifetime_and_auto_traits() {
    typification().test_expr(
        r#"
        type A = Box<dyn 'static + Send + FnOnce() -> u8>;
        type B = Box<dyn 'static + Send + Sync + Fn(A)>;
        fn main() {
            let b: B = Box::new(move |queued_write| {
                let x = queued_write();
                x;
              //^ u8
            });
        }
    "#,
    );
}

#[test]
fn closure_param_inferred_from_boxed_fn_with_auto_trait_in_call() {
    typification().test_expr(
        r#"
        fn register(f: Box<dyn Sync + Fn(u16) + Send + 'static>) {}
        fn main() {
            register(Box::new(|x| {
                x;
              //^ u16
            }));
        }
    "#,
    );
}

#[test]
fn fn_pointer_coercions() {
    type_check().check_by_text(
        r#"
        fn a() {}
        fn b() {}
        fn inc(x: i32) -> i32 { x + 1 }
        fn dec(x: i32) -> i32 { x - 1 }
        fn foo(s: &str) -> u64 { 0 }
        fn bar(s: &str) -> u64 { 0 }
        fn func<T: Fn(&str) -> u64>(v: Vec<T>) {}
        fn func_array<T: Fn(&str) -> u64>(v: [T; 2]) {}
        struct Table { ops: Vec<fn(i32) -> i32> }
        fn main() {
            func(vec![foo, bar]);
            func_array([foo, bar]);
            let fs = vec![foo, bar];
            func(fs);
            let v: Vec<fn()> = vec![a, b];
            let w: Vec<fn(i32) -> i32> = vec![inc, dec, |x| x * 2];
            let arr: [fn(); 2] = [a, b];
            let t = Table { ops: vec![inc, dec] };
            let mut u: Vec<fn()> = Vec::new();
            u.push(a);
            u.push(b);
            let o: Option<fn(i32) -> i32> = Some(inc);
            let s: &[fn()] = &[a, b];
            let x = if true { inc } else { dec };
            let y = match 0 { 0 => inc, _ => dec };
            let z = [a, b];
        }
    "#,
    );
}

#[test]
fn fn_pointer_coercion_mismatch() {
    type_check().check_by_text(
        r#"
        fn a() {}
        fn inc(x: i32) -> i32 { x + 1 }
        fn main() {
            let f: fn() = <error descr="mismatched types [E0308]expected `fn()`, found `fn(i32) -> i32 {inc}`">inc</error>;
        }
    "#,
    );
}
