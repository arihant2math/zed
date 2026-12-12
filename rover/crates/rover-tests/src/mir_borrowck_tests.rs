//! Regression tests for the MIR move analysis and borrow checker, which are enabled by default.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{MirBuildTestBase, RsInspectionsTestBase};

use crate::engine::RoverEngine;

fn check(text: &str) {
    set_unit_test_mode(true);
    RsInspectionsTestBase::with_inspection("RsBorrowCheckerInspection")
        .hooks(Arc::new(RoverEngine::new()))
        .descriptor(ProjectDescriptor::WithStdlib)
        .check_by_text(text);
}

#[test]
fn swap_by_destructuring_assignment() {
    check(
        r#"
        fn swap_and_use(mut a: String, mut b: String) -> String {
            (a, b) = (b, a);
            drop(a);
            b
        }
    "#,
    );
}

#[test]
fn use_after_destructuring_assignment_and_move() {
    check(
        r#"
        fn swap_and_use(mut a: String, mut b: String) -> String {
            (a, b) = (b, a);
            drop(a);
            <error descr="Use of moved value [E0382]">a</error>
        }
    "#,
    );
}

#[test]
fn destructuring_assignment_reinitializes_moved_values() {
    check(
        r#"
        fn f(mut a: String, mut b: String) -> String {
            drop(a);
            drop(b);
            (a, b) = (String::new(), String::new());
            drop(b);
            a
        }
    "#,
    );
}

#[test]
fn destructuring_assignment_moves_rhs() {
    check(
        r#"
        fn f(mut a: String, b: String) -> String {
            (a, _) = (b, 1);
            drop(a);
            <error descr="Use of moved value [E0382]">b</error>
        }
    "#,
    );
}

#[test]
fn destructuring_assignment_of_struct() {
    check(
        r#"
        struct S { x: String, y: String }
        fn f(val: S) -> String {
            let mut x;
            let mut y;
            S { x, y } = val;
            drop(y);
            drop(x);
            <error descr="Use of moved value [E0382]">x</error>
        }
    "#,
    );
}

#[test]
fn destructuring_assignment_of_nested_tuple_struct() {
    check(
        r#"
        struct P(String, (String, u32));
        fn f(p: P) -> String {
            let a;
            let b;
            let mut n = 0;
            P(a, (b, n)) = p;
            drop(b);
            n += 1;
            a
        }
    "#,
    );
}

#[test]
fn destructuring_assignment_with_rest_pattern() {
    check(
        r#"
        fn f(t: (String, String, String)) -> String {
            let a;
            let c;
            (a, .., c) = t;
            drop(c);
            a
        }
    "#,
    );
}

#[test]
fn destructuring_assignment_of_uninitialized_rhs() {
    check(
        r#"
        fn f() {
            let mut a = String::new();
            let b: String;
            (a, _) = (<error descr="Use of possibly uninitialized variable [E0381]">b</error>, 1);
            drop(a);
        }
    "#,
    );
}

#[test]
fn simple_assignment_of_value_that_needs_drop() {
    check(
        r#"
        fn f(mut a: String, b: String) -> String {
            drop(a);
            a = b;
            drop(<error descr="Use of moved value [E0382]">b</error>);
            a
        }
    "#,
    );
}

#[test]
fn move_in_println_arguments() {
    check(
        r#"
        fn f(s: String) {
            drop(s);
            println!("{}", <error descr="Use of moved value [E0382]">s</error>);
        }
    "#,
    );
}

#[test]
fn move_in_format_arguments() {
    check(
        r#"
        fn f(s: String) -> String {
            let t = s;
            format!("{} {}", t, <error descr="Use of moved value [E0382]">s</error>)
        }
    "#,
    );
}

#[test]
fn println_does_not_move() {
    check(
        r#"
        fn f(s: String) -> String {
            println!("{}", s);
            println!("{:?}", s);
            assert_eq!(s, s.clone(), "{}", s);
            s
        }
    "#,
    );
}

#[test]
fn no_move_while_borrowed_after_method_call() {
    check(
        r#"
        struct S;
        impl S { fn f(&self) -> u32 { 0 } }
        fn main() {
            let x = S;
            let n = x.f();
            let y = x;
            let m = n + 1;
        }
    "#,
    );
}

#[test]
fn move_of_other_value_while_borrowed() {
    check(
        r#"
        fn f(a: String, b: String) -> usize {
            let r = &a;
            let c = b;
            drop(c);
            r.len()
        }
    "#,
    );
}

#[test]
fn move_of_other_field_while_borrowed() {
    check(
        r#"
        struct S { a: String, b: String }
        fn f(s: S) -> usize {
            let r = &s.a;
            let b = s.b;
            drop(b);
            r.len()
        }
    "#,
    );
}

#[test]
fn move_while_borrowed() {
    check(
        r#"
        fn f(a: String) -> usize {
            let r = &a;
            let b = <error descr="A value was moved out while it was still borrowed [E0505]">a</error>;
            drop(b);
            r.len()
        }
    "#,
    );
}

#[test]
fn move_while_borrowed_through_returned_reference() {
    check(
        r#"
        struct S { s: String }
        impl S { fn get(&self) -> &String { &self.s } }
        fn f(x: S) -> usize {
            let r = x.get();
            let y = <error descr="A value was moved out while it was still borrowed [E0505]">x</error>;
            drop(y);
            r.len()
        }
    "#,
    );
}

#[test]
fn closure_capturing_reference() {
    check(
        r#"
        fn f(s: String) -> String {
            let r = &s;
            let g = || r.len();
            g();
            g();
            s
        }
    "#,
    );
}

#[test]
fn closure_capturing_by_reference_called_twice() {
    check(
        r#"
        fn f(s: String) -> String {
            let g = || s.len();
            g();
            g();
            s
        }
    "#,
    );
}

#[test]
fn moves_out_of_distinct_array_indices_in_match() {
    check(
        r#"
        fn f(v: [Option<String>; 2]) {
            match v {
                [Some(a), Some(b)] => { drop(a); drop(b); }
                [a, _] => { drop(a); }
            }
        }
    "#,
    );
}

#[test]
fn slice_pattern_with_at_binding_in_loop() {
    check(
        r#"
        fn f(mut items: &[String]) {
            loop {
                match items {
                    [first, rest @ ..] => {
                        drop(first);
                        items = rest;
                    }
                    [] => break,
                }
            }
        }
    "#,
    );
}

#[test]
fn at_binding_with_subpattern() {
    check(
        r#"
        #[derive(Clone, Copy)]
        enum E { A(u32), B }
        fn f(e: E) -> E {
            match e {
                x @ E::A(_) => x,
                y @ E::B => y,
            }
        }
    "#,
    );
}

#[test]
fn rest_binding_in_match_loop() {
    check(
        r#"
        fn f(chunks: Vec<[String; 3]>) {
            for chunk in chunks {
                match chunk {
                    [a @ .., last] => {
                        drop(a);
                        drop(last);
                    }
                }
            }
        }
    "#,
    );
}

#[test]
fn moves_out_of_array_prefix_and_rest() {
    check(
        r#"
        fn f(arr: [String; 3]) {
            let [first, rest @ ..] = arr;
            drop(first);
            drop(rest);
        }
    "#,
    );
}

#[test]
fn move_out_of_array_after_moving_element() {
    check(
        r#"
        fn f(arr: [String; 2]) {
            let [first, _] = arr;
            drop(first);
            drop(<error descr="Use of moved value">arr</error>);
        }
    "#,
    );
}

#[test]
fn or_patterns_in_loop() {
    check(
        r#"
        enum E { A(String), B(String), C }
        fn f(items: Vec<E>) {
            for item in items {
                match item {
                    E::A(s) | E::B(s) => drop(s),
                    E::C => {}
                }
            }
        }
    "#,
    );
}

#[test]
fn mutually_exclusive_cfg_feature_statements() {
    check(
        r#"
        fn f(s: String) {
            #[cfg(feature = "foo")]
            drop(s);
            #[cfg(not(feature = "foo"))]
            drop(s);
        }
    "#,
    );
}

#[test]
fn mutually_exclusive_cfg_feature_let_statements() {
    check(
        r#"
        fn f(s: String) -> String {
            #[cfg(feature = "foo")]
            let t = s;
            #[cfg(not(feature = "foo"))]
            let t = s;
            t
        }
    "#,
    );
}

#[test]
fn mutually_exclusive_cfg_feature_blocks() {
    check(
        r#"
        fn f(s: String) -> String {
            #[cfg(feature = "foo")]
            {
                return s;
            }
            #[cfg(not(feature = "foo"))]
            {
                return s;
            }
        }
    "#,
    );
}

#[test]
fn nested_or_patterns_in_loop() {
    check(
        r#"
        enum E { A(String), B(String) }
        fn f(items: Vec<(E, u8)>) {
            for item in items {
                match item {
                    (E::A(s) | E::B(s), 0) | (E::B(s), _) => drop(s),
                    _ => {}
                }
            }
        }
    "#,
    );
}

#[test]
fn closure_capturing_reference_in_loop() {
    check(
        r#"
        fn f(items: Vec<String>, prefix: String) {
            let p = &prefix;
            let check = |s: &String| s.starts_with(p.as_str());
            for item in items {
                if check(&item) {
                    drop(item);
                }
            }
            drop(prefix);
        }
    "#,
    );
}

#[test]
fn panic_diverges() {
    check(
        r#"
        fn f(c: bool, s: String) -> String {
            let x: String;
            if c {
                x = s;
            } else {
                panic!("no value");
            }
            x
        }
    "#,
    );
}

#[test]
fn use_after_move_in_loop() {
    check(
        r#"
        fn f(s: String) {
            loop {
                drop(<error descr="Use of moved value [E0382]">s</error>);
            }
        }
    "#,
    );
}

#[test]
fn assignment_through_shared_reference() {
    check(
        r#"
        struct Foo { a: i32 }
        fn main() {
            let mut foo = Foo { a: 1 };
            let bar = &foo;
            bar.a = 2;
        }
    "#,
    );
}

#[test]
fn destructuring_assignment_of_moved_value_in_loop() {
    check(
        r#"
        fn split(mut rest: Vec<u8>, keys: &[u8]) -> usize {
            let mut total = 0;
            for k in keys {
                let evens;
                (evens, rest) = rest.into_iter().partition::<Vec<u8>, _>(|&a| a == *k);
                total += evens.len();
            }
            total
        }
    "#,
    );
}

#[test]
fn destructuring_assignment_initializes_declared_local() {
    check(
        r#"
        fn pair() -> (String, String) { (String::new(), String::new()) }
        fn f() -> String {
            let a;
            let b;
            (a, b) = pair();
            drop(b);
            a
        }
    "#,
    );
}

#[test]
fn copy_field_through_overloaded_deref() {
    check(
        r#"
        use std::sync::Arc;
        pub struct Tail { pub rx: usize, pub name: String }
        fn take(a: usize) -> usize { a }
        fn shared(a: Arc<Tail>) -> usize { take(a.rx) + take(a.rx) }
        fn nested(a: Arc<Arc<Tail>>) -> usize { take(a.rx) + a.name.len() }
    "#,
    );
}

#[test]
fn copy_field_of_overloaded_index() {
    check(
        r#"
        pub struct P { pub a: usize }
        fn take(a: usize) -> usize { a }
        fn first(v: Vec<P>) -> usize { take(v[0].a) + take(v[1].a) }
        fn nested(v: Vec<Vec<P>>, i: usize) -> usize { take(v[i][0].a) }
        fn assign(mut v: Vec<P>) -> usize { v[0].a = 1; take(v[0].a) }
    "#,
    );
}

#[test]
fn use_of_moved_value_through_overloaded_deref_and_index() {
    check(
        r#"
        use std::sync::Arc;
        pub struct Tail { pub rx: usize }
        fn take(a: usize) -> usize { a }
        fn deref(a: Arc<Tail>) -> usize {
            drop(a);
            take(<error descr="Use of moved value [E0382]">a</error>.rx)
        }
        fn index(v: Vec<usize>) -> usize {
            drop(v);
            take(<error descr="Use of moved value [E0382]">v</error>[0])
        }
    "#,
    );
}

#[test]
fn overloaded_deref_adjustment_mir() {
    MirBuildTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .check(
            r#"
        use std::rc::Rc;
        struct S { a: i32 }
        fn foo(s: Rc<S>) {
            let a = s.a;
        }
    "#,
            OVERLOADED_DEREF_ADJUSTMENT_MIR,
        );
}

const OVERLOADED_DEREF_ADJUSTMENT_MIR: &str = r#"fn foo(_1: Rc<S>) -> () {
    debug s => _1;                       // in scope 0 at src/main.rs:4:16: 4:17
    let mut _0: ();                      // return place in scope 0 at src/main.rs:4:26: 4:26
    let _2: i32;                         // in scope 0 at src/main.rs:5:17: 5:18
    let mut _3: &S;                      // in scope 0 at src/main.rs:5:21: 5:22
    let mut _4: &Rc<S>;                  // in scope 0 at src/main.rs:5:21: 5:22
    scope 1 {
        debug a => _2;                   // in scope 1 at src/main.rs:5:17: 5:18
    }

    bb0: {
        StorageLive(_2);                 // scope 0 at src/main.rs:5:17: 5:18
        StorageLive(_3);                 // scope 0 at src/main.rs:5:21: 5:22
        StorageLive(_4);                 // scope 0 at src/main.rs:5:21: 5:22
        _4 = &_1;                        // scope 0 at src/main.rs:5:21: 5:22
        _3 = deref(move _4) -> [return: bb1, unwind: bb2]; // scope 0 at src/main.rs:5:21: 5:22
    }

    bb1: {
        StorageDead(_4);                 // scope 0 at src/main.rs:5:21: 5:22
        _2 = ((*_3).0: i32);             // scope 0 at src/main.rs:5:21: 5:24
        FakeRead(ForLet(None), _2);      // scope 0 at src/main.rs:5:17: 5:18
        StorageDead(_3);                 // scope 0 at src/main.rs:5:24: 5:25
        _0 = const ();                   // scope 0 at src/main.rs:4:26: 6:10
        StorageDead(_2);                 // scope 0 at src/main.rs:6:9: 6:10
        return;                          // scope 0 at src/main.rs:6:10: 6:10
    }

    bb2 (cleanup): {
        resume;                          // scope 0 at src/main.rs:4:9: 6:10
    }
}"#;
