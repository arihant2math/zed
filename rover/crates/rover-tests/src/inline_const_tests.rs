//! Regression tests for inline `const { ... }` expressions and inline const patterns.

use std::sync::Arc;

use rover_base::experiments::RsExperiments;
use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    MirBuildTestBase, RsAnnotatorTestBase, RsInspectionsTestBase, RsParsingTestBase,
    RsTypificationTestBase,
};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn error_annotator(rustc_version: &str) -> RsAnnotatorTestBase {
    RsAnnotatorTestBase::with_annotators(&["RsErrorAnnotator"])
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .mock_rustc_version(rustc_version)
}

fn inspection(name: &str) -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection(name)
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn mir_borrow_checker() -> RsInspectionsTestBase {
    inspection("RsBorrowCheckerInspection")
        .experimental_feature(RsExperiments::MIR_MOVE_ANALYSIS, true)
        .experimental_feature(RsExperiments::MIR_BORROW_CHECK, true)
}

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

#[test]
fn inline_const_pattern_parses() {
    RsParsingTestBase::new("").check_tree(
        "fn f() { match 0 { const { 1 } => {} const { 2 }..=const { 3 } => {} } }",
        r#"FILE
  RsFunctionImpl(FUNCTION)
    PsiElement(fn)('fn')
    PsiWhiteSpace(' ')
    PsiElement(identifier)('f')
    RsValueParameterListImpl(VALUE_PARAMETER_LIST)
      PsiElement(()('(')
      PsiElement())(')')
    PsiWhiteSpace(' ')
    RsBlockImpl(BLOCK)
      PsiElement({)('{')
      PsiWhiteSpace(' ')
      RsExprStmtImpl(EXPR_STMT)
        RsMatchExprImpl(MATCH_EXPR)
          PsiElement(match)('match')
          PsiWhiteSpace(' ')
          RsLitExprImpl(LIT_EXPR)
            PsiElement(INTEGER_LITERAL)('0')
          PsiWhiteSpace(' ')
          RsMatchBodyImpl(MATCH_BODY)
            PsiElement({)('{')
            PsiWhiteSpace(' ')
            RsMatchArmImpl(MATCH_ARM)
              RsPatConstImpl(PAT_CONST)
                RsBlockExprImpl(BLOCK_EXPR)
                  PsiElement(const)('const')
                  PsiWhiteSpace(' ')
                  RsBlockImpl(BLOCK)
                    PsiElement({)('{')
                    PsiWhiteSpace(' ')
                    RsExprStmtImpl(EXPR_STMT)
                      RsLitExprImpl(LIT_EXPR)
                        PsiElement(INTEGER_LITERAL)('1')
                    PsiWhiteSpace(' ')
                    PsiElement(})('}')
              PsiWhiteSpace(' ')
              PsiElement(=>)('=>')
              PsiWhiteSpace(' ')
              RsBlockExprImpl(BLOCK_EXPR)
                RsBlockImpl(BLOCK)
                  PsiElement({)('{')
                  PsiElement(})('}')
            PsiWhiteSpace(' ')
            RsMatchArmImpl(MATCH_ARM)
              RsPatRangeImpl(PAT_RANGE)
                RsPatConstImpl(PAT_CONST)
                  RsBlockExprImpl(BLOCK_EXPR)
                    PsiElement(const)('const')
                    PsiWhiteSpace(' ')
                    RsBlockImpl(BLOCK)
                      PsiElement({)('{')
                      PsiWhiteSpace(' ')
                      RsExprStmtImpl(EXPR_STMT)
                        RsLitExprImpl(LIT_EXPR)
                          PsiElement(INTEGER_LITERAL)('2')
                      PsiWhiteSpace(' ')
                      PsiElement(})('}')
                PsiElement(..=)('..=')
                RsPatConstImpl(PAT_CONST)
                  RsBlockExprImpl(BLOCK_EXPR)
                    PsiElement(const)('const')
                    PsiWhiteSpace(' ')
                    RsBlockImpl(BLOCK)
                      PsiElement({)('{')
                      PsiWhiteSpace(' ')
                      RsExprStmtImpl(EXPR_STMT)
                        RsLitExprImpl(LIT_EXPR)
                          PsiElement(INTEGER_LITERAL)('3')
                      PsiWhiteSpace(' ')
                      PsiElement(})('}')
              PsiWhiteSpace(' ')
              PsiElement(=>)('=>')
              PsiWhiteSpace(' ')
              RsBlockExprImpl(BLOCK_EXPR)
                RsBlockImpl(BLOCK)
                  PsiElement({)('{')
                  PsiElement(})('}')
            PsiWhiteSpace(' ')
            PsiElement(})('}')
      PsiWhiteSpace(' ')
      PsiElement(})('}')
"#,
    );
}

#[test]
fn inline_const_is_stable_since_rust_1_79() {
    error_annotator("1.79.0").check_errors(
        r#"
        fn foo(a: i32, b: i32) {}
        fn make_array<const N: usize>() -> [Option<String>; N] {
            [const { None }; N]
        }
        fn main() {
            const { 0 };
            let x = const { 1 };
            foo(const { 2 }, const { 3 });
        }
    "#,
    );
}

#[test]
fn inline_const_is_experimental_before_rust_1_79() {
    error_annotator("1.78.0").check_errors(
        r#"
        fn main() {
            let x = <error descr="inline const is experimental [E0658]">const</error> { 1 };
        }
    "#,
    );
}

#[test]
fn inline_const_repeat_operand_type() {
    typification().test_expr(
        r#"
        fn make_array<const N: usize>() -> [Option<String>; N] {
            let a = [const { None }; N];
            a
        } //^ [Option<String>; N]
    "#,
    );
}

#[test]
fn inline_const_array_length() {
    typification().test_expr(
        r#"
        fn main() {
            let a = [0u8; const { 1 + 1 }];
            a;
        } //^ [u8; 2]
    "#,
    );
}

#[test]
fn inline_const_generic_argument() {
    typification().test_expr(
        r#"
        fn zeros<const N: usize>() -> [u8; N] { [0; N] }
        fn main() {
            let a = zeros::<{ const { 1 + 2 } }>();
            a;
        } //^ [u8; 3]
    "#,
    );
}

#[test]
fn inline_const_repeat_operand_without_errors() {
    inspection("RsTypeCheckInspection").check_by_text(
        r#"
        fn make_array<const N: usize>() -> [Option<String>; N] {
            [const { None }; N]
        }
    "#,
    );
}

#[test]
fn inline_const_pattern_type_checks_against_scrutinee() {
    inspection("RsTypeCheckInspection").check_by_text(
        r#"
        fn classify(x: u32) -> &'static str {
            match x {
                const { 1 + 1 } => "two",
                _ => "other",
            }
        }
    "#,
    );
}

#[test]
fn inline_const_pattern_type_mismatch() {
    inspection("RsTypeCheckInspection").check_by_text(
        r#"
        fn classify(x: u32) -> &'static str {
            match x {
                <error descr="mismatched types [E0308]expected `u32`, found `bool`">const { true }</error> => "two",
                _ => "other",
            }
        }
    "#,
    );
}

#[test]
fn inline_const_pattern_exhaustiveness() {
    inspection("RsNonExhaustiveMatch").check_by_text(
        r#"
        fn classify(x: u32, b: bool) {
            match b {
                const { true } => {}
                const { !true } => {}
            }
            <error descr="Match must be exhaustive [E0004]">match</error> x {
                const { 1 + 1 } => {}
            }
        }
    "#,
    );
}

#[test]
fn inline_const_enum_pattern_exhaustiveness() {
    inspection("RsNonExhaustiveMatch").check_by_text(
        r#"
        enum E { A, B }
        fn classify(e: E) {
            match e {
                const { E::A } => {}
                E::B => {}
            }
            <error descr="Match must be exhaustive [E0004]">match</error> e {
                const { E::A } => {}
            }
        }
    "#,
    );
}

#[test]
fn borrow_check_function_with_inline_const() {
    mir_borrow_checker().check_by_text(
        r#"
        fn make_array<const N: usize>() -> [Option<String>; N] {
            [const { None }; N]
        }
        fn consume(_: Option<String>) {}
        fn classify(x: u32, s: String) -> String {
            match x {
                const { 1 + 1 } => s,
                _ => s,
            }
        }
        fn main() {
            let s = String::new();
            let x = const { match 1 { 1 => 2, _ => 3 } };
            let a: [Option<String>; 3] = [const { None }; 3];
            if x > 1 {
                consume(const { None });
            }
            consume(Some(s));
            drop(a);
            drop(<error descr="Use of moved value [E0382]">a</error>);
        }
    "#,
    );
}

#[test]
fn mir_of_inline_const() {
    MirBuildTestBase::new().hooks(engine()).check(
        r#"
        fn main() {
            let a = const { 1 + 1 };
            let b: [Option<i32>; 2] = [const { None }; 2];
        }
    "#,
        r#"fn main() -> () {
    let mut _0: ();                      // return place in scope 0 at src/main.rs:2:19: 2:19
    let _1: i32;                         // in scope 0 at src/main.rs:3:17: 3:18
    scope 1 {
        debug a => _1;                   // in scope 1 at src/main.rs:3:17: 3:18
        let _2: [Option<i32>; 2];        // in scope 1 at src/main.rs:4:17: 4:18
        scope 2 {
            debug b => _2;               // in scope 2 at src/main.rs:4:17: 4:18
        }
    }

    bb0: {
        StorageLive(_1);                 // scope 0 at src/main.rs:3:17: 3:18
        _1 = const _;                    // scope 0 at src/main.rs:3:21: 3:36
        FakeRead(ForLet(None), _1);      // scope 0 at src/main.rs:3:17: 3:18
        StorageLive(_2);                 // scope 1 at src/main.rs:4:17: 4:18
        _2 = [const _; 2];               // scope 1 at src/main.rs:4:39: 4:58
        FakeRead(ForLet(None), _2);      // scope 1 at src/main.rs:4:17: 4:18
        _0 = const ();                   // scope 0 at src/main.rs:2:19: 5:10
        StorageDead(_2);                 // scope 1 at src/main.rs:5:9: 5:10
        StorageDead(_1);                 // scope 0 at src/main.rs:5:9: 5:10
        return;                          // scope 0 at src/main.rs:5:10: 5:10
    }
}"#,
    );
}
