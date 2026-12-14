//! Regression tests for parser false positives found by QA round 4 on code that `cargo check`
//! accepts.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    RsInspectionsTestBase, RsParsingTestBase, RsResolveTestBase, RsTypificationTestBase,
};

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn inspection(name: &str) -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection(name)
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn resolve() -> RsResolveTestBase {
    RsResolveTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

#[test]
fn brace_macro_call_as_method_receiver_tree() {
    RsParsingTestBase::new("").check_tree(
        "fn f() { m! {}.len() }",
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
        RsDotExprImpl(DOT_EXPR)
          RsMacroExprImpl(MACRO_EXPR)
            RsMacroCallImpl(MACRO_CALL)
              RsPathImpl(PATH)
                PsiElement(identifier)('m')
              PsiElement(!)('!')
              PsiWhiteSpace(' ')
              RsMacroArgumentImpl(MACRO_ARGUMENT)
                PsiElement({)('{')
                PsiElement(})('}')
          PsiElement(.)('.')
          RsMethodCallImpl(METHOD_CALL)
            PsiElement(identifier)('len')
            RsValueArgumentListImpl(VALUE_ARGUMENT_LIST)
              PsiElement(()('(')
              PsiElement())(')')
      PsiWhiteSpace(' ')
      PsiElement(})('}')
"#,
    );
}

#[test]
fn brace_macro_call_followed_by_try_operator_tree() {
    RsParsingTestBase::new("").check_tree(
        "fn f() { m! {}?; }",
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
        RsTryExprImpl(TRY_EXPR)
          RsMacroExprImpl(MACRO_EXPR)
            RsMacroCallImpl(MACRO_CALL)
              RsPathImpl(PATH)
                PsiElement(identifier)('m')
              PsiElement(!)('!')
              PsiWhiteSpace(' ')
              RsMacroArgumentImpl(MACRO_ARGUMENT)
                PsiElement({)('{')
                PsiElement(})('}')
          PsiElement(?)('?')
        PsiElement(;)(';')
      PsiWhiteSpace(' ')
      PsiElement(})('}')
"#,
    );
}

#[test]
fn brace_macro_call_statement_is_not_an_operand() {
    RsParsingTestBase::new("").check_tree(
        "fn f() { m! {} - 1 }",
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
      RsMacroCallImpl(MACRO_CALL)
        RsPathImpl(PATH)
          PsiElement(identifier)('m')
        PsiElement(!)('!')
        PsiWhiteSpace(' ')
        RsMacroArgumentImpl(MACRO_ARGUMENT)
          PsiElement({)('{')
          PsiElement(})('}')
      PsiWhiteSpace(' ')
      RsExprStmtImpl(EXPR_STMT)
        RsUnaryExprImpl(UNARY_EXPR)
          PsiElement(-)('-')
          PsiWhiteSpace(' ')
          RsLitExprImpl(LIT_EXPR)
            PsiElement(INTEGER_LITERAL)('1')
      PsiWhiteSpace(' ')
      PsiElement(})('}')
"#,
    );
}

#[test]
fn method_call_on_brace_macro_call_in_tail_position_has_no_errors() {
    inspection("RsUnresolvedReferenceInspection").check_by_text(
        r#"
        macro_rules! record {
            ($($k:literal => $v:expr),* $(,)?) => {
                vec![$(($k, $v)),*]
            };
        }
        pub fn into_len() -> usize {
            record! {
                "left" => 1,
                "right" => 2,
            }
            .len()
        }
        pub fn statement() -> usize {
            record! { "a" => 1 }.len();
            record! { "b" => 2 }
            .len()
        }
    "#,
    );
}

#[test]
fn type_of_method_call_on_brace_macro_call() {
    typification().test_expr(
        r#"
        macro_rules! record {
            ($($k:literal => $v:expr),* $(,)?) => {
                vec![$(($k, $v)),*]
            };
        }
        fn f() {
            record! {
                "left" => 1u8,
                "right" => 2u8,
            }
            .len();
          //^ usize
        }
    "#,
    );
}

#[test]
fn resolve_method_called_on_brace_macro_call() {
    resolve().check_by_code(
        r#"
        struct S;
        impl S {
            fn into_value(self, span: u32) -> u32 { span }
             //X
        }
        macro_rules! record { ($($t:tt)*) => { S }; }
        fn f(span: u32) -> u32 {
            record! { "left" => 1 }
            .into_value(span)
            //^
        }
    "#,
    );
}
