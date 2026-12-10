//! Regression tests for `let` chains (stable since Rust 1.88 in edition 2024): type inference of
//! bindings introduced by earlier `let` clauses, move analysis of `let` chains inside loops and
//! diverging scrutinees of `if let`.

use std::sync::Arc;

use rover_base::experiments::RsExperiments;
use rover_base::openapiext::set_unit_test_mode;
use rover_cargo::project::workspace::Edition;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    MirBuildTestBase, RsAnnotatorTestBase, RsInspectionsTestBase, RsTypificationTestBase,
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
        .edition(Edition::Edition2024)
}

fn borrow_checker(mir_move_analysis: bool) -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection("RsBorrowCheckerInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .edition(Edition::Edition2024)
        .experimental_feature(RsExperiments::MIR_MOVE_ANALYSIS, mir_move_analysis)
}

#[test]
fn let_chain_in_loop_is_stable() {
    RsAnnotatorTestBase::with_annotators(&["RsErrorAnnotator"])
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .edition(Edition::Edition2024)
        .mock_rustc_version("1.88.0")
        .check_errors(
            r#"
        fn find(items: Vec<Option<String>>) -> Option<String> {
            for item in items {
                if let Some(s) = item && s.starts_with("ok") {
                    return Some(s);
                }
            }
            None
        }
    "#,
        );
}

#[test]
fn binding_of_let_clause_in_next_clause() {
    typification().test_expr(
        r#"
        fn find(items: Vec<Option<String>>) {
            for item in items {
                if let Some(s) = item && s.starts_with("ok") {
                    s;
                } //^ String
            }
        }
    "#,
    );
}

#[test]
fn binding_of_let_clause_in_next_let_clause() {
    typification().test_expr(
        r#"
        fn foo(x: Option<Option<u8>>) {
            if let Some(a) = x && let Some(b) = a {
                b;
            } //^ u8
        }
    "#,
    );
}

#[test]
fn binding_of_let_clause_in_condition() {
    typification().test_expr(
        r#"
        fn foo(x: Option<u16>) {
            if let Some(a) = x && a > 1 {}
                                //^ u16
        }
    "#,
    );
}

#[test]
fn binding_of_while_let_chain() {
    typification().test_expr(
        r#"
        fn foo(mut xs: Vec<i64>) {
            while let Some(x) = xs.pop() && x > 0 && let Some(y) = x.checked_mul(2) {
                y;
            } //^ i64
        }
    "#,
    );
}

#[test]
fn binding_of_diverging_scrutinee_of_if_let() {
    typification().test_expr(
        r#"
        fn foo() -> i32 {
            if let Some(x) = return 1 {
                let y: u8 = x;
            }             //^ u8
            0
        }
    "#,
    );
}

#[test]
fn diverging_scrutinee_of_if_let() {
    typification().test_expr(
        r#"
        fn foo() -> i32 {
            let a = if let Some(x) = return 1 { x } else { 2 };
            a;
          //^ i32
        }
    "#,
    );
}

const LOOPS: &str = r#"
    fn for_loop(items: Vec<Option<String>>) -> Option<String> {
        for item in items {
            if let Some(s) = item && s.starts_with("ok") {
                return Some(s);
            }
        }
        None
    }

    fn while_loop(mut items: Vec<Option<String>>) -> Option<String> {
        while let Some(item) = items.pop() && let Some(s) = item {
            if s.is_empty() { continue; }
            return Some(s);
        }
        None
    }

    fn loop_(mut items: Vec<Option<String>>) -> Vec<String> {
        let mut result = Vec::new();
        loop {
            if let Some(item) = items.pop() && let Some(s) = item && !s.is_empty() {
                result.push(s);
                continue;
            }
            break;
        }
        result
    }

    fn let_else_in_loop(mut items: Vec<Option<String>>) -> Vec<String> {
        let mut result = Vec::new();
        loop {
            let Some(item) = items.pop() else { break; };
            if let Some(s) = item && !s.is_empty() && let Some(t) = Some(s) {
                result.push(t);
            }
        }
        result
    }

    fn reassigned(mut x: Option<String>) -> Vec<String> {
        let mut result = Vec::new();
        'outer: loop {
            if let Some(s) = x && s.len() > 1 {
                result.push(s);
            }
            x = None;
            loop {
                break 'outer;
            }
        }
        result
    }
"#;

#[test]
fn no_move_error_in_let_chain_in_loops() {
    borrow_checker(false).check_errors(LOOPS);
}

#[test]
fn no_move_error_in_let_chain_in_loops_mir() {
    borrow_checker(true).check_errors(LOOPS);
}

#[test]
fn move_error_in_let_chain_moved_in_previous_iteration() {
    borrow_checker(false).check_errors(
        r#"
        fn foo(x: Option<String>) {
            loop {
                if let <error descr="Use of moved value">Some(s)</error> = x && s.len() > 1 {
                    drop(s);
                }
            }
        }
    "#,
    );
}

#[test]
fn move_error_in_let_chain_moved_in_previous_iteration_mir() {
    borrow_checker(true).check_errors(
        r#"
        fn foo(x: Option<String>) {
            loop {
                if let <error descr="Use of moved value [E0382]">Some(<error descr="Use of moved value [E0382]">s</error>)</error> = <error descr="Use of moved value [E0382]">x</error> && s.len() > 1 {
                    drop(s);
                }
            }
        }
    "#,
    );
}

#[test]
fn diverging_scrutinee_of_if_let_has_no_errors() {
    borrow_checker(true).check_errors(
        r#"
        fn foo(s: String) -> i32 {
            if let Some(x) = return 1 { drop(s); x } else { drop(s); 2 }
        }
    "#,
    );
}

#[test]
fn let_chain_mir() {
    MirBuildTestBase::new()
        .hooks(engine())
        .edition(Edition::Edition2024)
        .check(
            r#"
        fn main() {
            let x: Option<String> = None;
            loop {
                if let Some(s) = x && s.len() > 1 {
                    return;
                }
                continue;
            }
        }
    "#,
            LET_CHAIN_MIR,
        );
}

const LET_CHAIN_MIR: &str = r#"fn main() -> () {
    let mut _0: ();                      // return place in scope 0 at src/main.rs:2:19: 2:19
    let _1: Option<String>;              // in scope 0 at src/main.rs:3:17: 3:18
    let mut _2: !;                       // in scope 0 at src/main.rs:4:13: 9:14
    let mut _3: ();                      // in scope 0 at src/main.rs:2:9: 10:10
    let _4: ();                          // in scope 0 at src/main.rs:5:17: 7:18
    let mut _5: isize;                   // in scope 0 at src/main.rs:5:24: 5:31
    let mut _7: bool;                    // in scope 0 at src/main.rs:5:39: 5:50
    let mut _8: usize;                   // in scope 0 at src/main.rs:5:39: 5:46
    let mut _9: &String;                 // in scope 0 at src/main.rs:5:39: 5:46
    scope 1 {
        debug x => _1;                   // in scope 1 at src/main.rs:3:17: 3:18
        debug s => _6;                   // in scope 1 at src/main.rs:5:29: 5:30
        let _6: String;                  // in scope 1 at src/main.rs:5:29: 5:30
    }

    bb0: {
        StorageLive(_1);                 // scope 0 at src/main.rs:3:17: 3:18
        _1 = Option::None;               // scope 0 at src/main.rs:3:37: 3:41
        FakeRead(ForLet(None), _1);      // scope 0 at src/main.rs:3:17: 3:18
        StorageLive(_2);                 // scope 1 at src/main.rs:4:13: 9:14
        goto -> bb1;                     // scope 1 at src/main.rs:4:13: 9:14
    }

    bb1: {
        falseUnwind -> [real: bb2, unwind: bb18]; // scope 1 at src/main.rs:4:13: 9:14
    }

    bb2: {
        StorageLive(_4);                 // scope 1 at src/main.rs:5:17: 7:18
        FakeRead(ForMatchedPlace(None), _1); // scope 1 at src/main.rs:5:34: 5:35
        _5 = discriminant(_1);           // scope 1 at src/main.rs:5:24: 5:31
        switchInt(move _5) -> [1: bb4, otherwise: bb3]; // scope 1 at src/main.rs:5:24: 5:31
    }

    bb3: {
        goto -> bb11;                    // scope 1 at src/main.rs:5:34: 5:35
    }

    bb4: {
        falseEdge -> [real: bb5, imaginary: bb3]; // scope 1 at src/main.rs:5:24: 5:31
    }

    bb5: {
        StorageLive(_6);                 // scope 1 at src/main.rs:5:29: 5:30
        _6 = move ((_1 as Some).0: String); // scope 1 at src/main.rs:5:29: 5:30
        StorageLive(_7);                 // scope 1 at src/main.rs:5:39: 5:50
        StorageLive(_8);                 // scope 1 at src/main.rs:5:39: 5:46
        StorageLive(_9);                 // scope 1 at src/main.rs:5:39: 5:46
        _9 = &_6;                        // scope 1 at src/main.rs:5:39: 5:46
        _8 = len(move _9) -> [return: bb6, unwind: bb18]; // scope 1 at src/main.rs:5:39: 5:46
    }

    bb6: {
        StorageDead(_9);                 // scope 1 at src/main.rs:5:45: 5:46
        _7 = Gt(move _8, const 1_usize); // scope 1 at src/main.rs:5:39: 5:50
        StorageDead(_8);                 // scope 1 at src/main.rs:5:49: 5:50
        switchInt(move _7) -> [0: bb8, otherwise: bb7]; // scope 1 at src/main.rs:5:39: 5:50
    }

    bb7: {
        _0 = const ();                   // scope 1 at src/main.rs:6:21: 6:27
        goto -> bb16;                    // scope 1 at src/main.rs:6:21: 6:27
    }

    bb8: {
        goto -> bb10;                    // scope 1 at src/main.rs:5:39: 5:50
    }

    bb9: {
        _4 = const ();                   // scope 1 at src/main.rs:5:51: 7:18
        StorageDead(_6);                 // scope 1 at src/main.rs:7:17: 7:18
        goto -> bb12;                    // scope 1 at src/main.rs:5:17: 7:18
    }

    bb10: {
        StorageDead(_6);                 // scope 1 at src/main.rs:7:17: 7:18
        goto -> bb11;                    // scope 1 at src/main.rs:7:17: 7:18
    }

    bb11: {
        _4 = const ();                   // scope 1 at src/main.rs:7:18: 7:18
        goto -> bb12;                    // scope 1 at src/main.rs:5:17: 7:18
    }

    bb12: {
        StorageDead(_7);                 // scope 1 at src/main.rs:7:17: 7:18
        StorageDead(_4);                 // scope 1 at src/main.rs:7:17: 7:18
        goto -> bb1;                     // scope 1 at src/main.rs:8:17: 8:25
    }

    bb13: {
        _3 = const ();                   // scope 1 at src/main.rs:4:18: 9:14
        goto -> bb1;                     // scope 1 at src/main.rs:4:13: 9:14
    }

    bb14: {
        unreachable;                     // scope 1 at src/main.rs:4:13: 9:14
    }

    bb15: {
        StorageDead(_2);                 // scope 1 at src/main.rs:9:13: 9:14
        StorageDead(_1);                 // scope 0 at src/main.rs:10:9: 10:10
        goto -> bb17;                    // scope 0 at src/main.rs:10:10: 10:10
    }

    bb16: {
        StorageDead(_6);                 // scope 1 at src/main.rs:7:17: 7:18
        StorageDead(_7);                 // scope 1 at src/main.rs:7:17: 7:18
        StorageDead(_4);                 // scope 1 at src/main.rs:7:17: 7:18
        StorageDead(_2);                 // scope 1 at src/main.rs:9:13: 9:14
        StorageDead(_1);                 // scope 0 at src/main.rs:10:9: 10:10
        goto -> bb17;                    // scope 0 at src/main.rs:10:10: 10:10
    }

    bb17: {
        return;                          // scope 0 at src/main.rs:10:10: 10:10
    }

    bb18 (cleanup): {
        resume;                          // scope 0 at src/main.rs:2:9: 10:10
    }
}"#;
