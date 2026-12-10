//! Completion reuses the cached inference result of the function it runs in instead of
//! inferring the types of the file copy with the dummy identifier once more.

use std::sync::Arc;

use rover_base::openapiext::{TestmarkPred, set_unit_test_mode};
use rover_core::psi::element::{
    AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::types::{InferenceTestmarks, self_inference_result};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::RsCompletionTestBase;

use crate::engine::RoverEngine;

fn engine() -> Arc<RoverEngine> {
    set_unit_test_mode(true);
    Arc::new(RoverEngine::new())
}

fn completion() -> RsCompletionTestBase {
    RsCompletionTestBase::new()
        .hooks(engine())
        .skip_test_wrapping()
}

fn reusing() -> RsCompletionTestBase {
    completion()
        .check_testmark_hit(&InferenceTestmarks::ORIGINAL_REUSED_FOR_FILE_COPY)
        .check_testmark_not_hit(&InferenceTestmarks::FILE_COPY_INFERRED)
}

fn inferring_copy() -> RsCompletionTestBase {
    completion().check_testmark_hit(&InferenceTestmarks::FILE_COPY_INFERRED)
}

#[test]
fn dot_completion_without_prefix() {
    reusing().check_contains_completion(
        &["field", "method"],
        r#"
        struct S { field: i32 }
        impl S { fn method(&self) {} }
        fn big_fn(s: S) {
            let a = 1;
            let b = a + 2;
            s./*caret*/
        }
    "#,
    );
}

#[test]
fn dot_completion_with_prefix() {
    reusing().check_contains_completion(
        &["method_a", "method_b"],
        r#"
        struct S;
        impl S { fn method_a(&self) {} fn method_b(&self) -> i32 { 0 } }
        fn big_fn(s: S) {
            let x = s.method_b();
            s.met/*caret*/
        }
    "#,
    );
}

#[test]
fn dot_completion_before_statement() {
    reusing().check_contains_completion(
        &["field"],
        r#"
        struct S { field: i32 }
        fn big_fn(s: S) -> i32 {
            let v = s./*caret*/;
            v
        }
    "#,
    );
}

#[test]
fn dot_completion_on_vec_of_strings() {
    reusing()
        .descriptor(ProjectDescriptor::WithStdlib)
        .check_contains_completion(
            &["len", "push"],
            r#"
            fn big_fn(v: Vec<String>) {
                let first = v.first();
                v./*caret*/
            }
        "#,
        );
}

#[test]
fn dot_completion_in_generic_function() {
    reusing().check_contains_completion(
        &["foo"],
        r#"
        trait Foo { fn foo(&self); }
        fn big_fn<T: Foo>(t: T) {
            t./*caret*/
        }
    "#,
    );
}

#[test]
fn path_completion_of_local_variable() {
    reusing().do_single_completion(
        r#"
        fn big_fn() {
            let foobar = 92;
            let s = String::new();
            foo/*caret*/
        }
    "#,
        r#"
        fn big_fn() {
            let foobar = 92;
            let s = String::new();
            foobar/*caret*/
        }
    "#,
    );
}

#[test]
fn path_completion_with_expected_type() {
    reusing().check_contains_completion(
        &["foo_i32", "foo_str"],
        r#"
        fn big_fn(foo_i32: i32, foo_str: &str) {
            let x: i32 = 1 + foo/*caret*/;
        }
    "#,
    );
}

#[test]
fn copy_is_inferred_if_completion_adds_an_expression() {
    inferring_copy().check_contains_completion(
        &["y"],
        r#"
        fn big_fn() {
            let y = 1;
            let x: i32 = /*caret*/;
        }
    "#,
    );
}

#[test]
fn copy_is_inferred_if_the_prefix_refers_to_something() {
    inferring_copy().check_contains_completion(
        &["foo", "foobar"],
        r#"
        fn big_fn(foo: i32, foobar: i32) {
            foo/*caret*/
        }
    "#,
    );
}

#[test]
fn copy_is_inferred_inside_macro_call() {
    inferring_copy().check_contains_completion(
        &["field"],
        r#"
        struct S { field: i32 }
        macro_rules! id { ($($t:tt)*) => { $($t)* }; }
        fn big_fn(s: S) {
            id!(s./*caret*/);
        }
    "#,
    );
}

#[test]
fn copy_is_inferred_with_local_items() {
    inferring_copy().check_contains_completion(
        &["field"],
        r#"
        fn big_fn() {
            struct Local { field: i32 }
            let s = Local { field: 1 };
            s./*caret*/
        }
    "#,
    );
}

fn function_owner(fixture: &TestFixture, name: &str) -> AnyRsInferenceContextOwner {
    let db: &RoverDb = fixture.db();
    let root = db.rust_syntax(fixture.file_id()).expect("a Rust file");
    root.descendants()
        .filter(|it| it.kind() == SyntaxKind::FUNCTION.raw())
        .filter_map(|it| AnyRsInferenceContextOwner::from_psi_node(PsiNode::new(RsNode::from(it))))
        .find(|it| {
            it.psi()
                .syntax(db)
                .children_with_tokens()
                .any(|child| child.as_token().is_some_and(|token| token.text() == name))
        })
        .expect("the function")
}

#[test]
fn completion_hits_the_cached_inference_of_the_original_function() {
    RsTestBase::new()
        .hooks(engine())
        .skip_test_wrapping()
        .run(|fixture| {
            fixture.inline_file(
                r#"
struct S { field: i32 }
impl S { fn method(&self) {} }
fn big_fn(s: S) {
    let a = 1;
    s./*caret*/
}
"#,
                "main.rs",
            );
            let owner = function_owner(fixture, "big_fn");
            let before = self_inference_result(fixture.db(), &owner);
            InferenceTestmarks::FILE_COPY_INFERRED.check_not_hit(|| {
                for _ in 0..2 {
                    let variants = RsCompletionTestBase::complete_basic(fixture).expect("a lookup");
                    assert!(variants.iter().any(|it| it == "field"), "{variants:?}");
                    assert!(variants.iter().any(|it| it == "method"), "{variants:?}");
                }
            });
            let after = self_inference_result(fixture.db(), &owner);
            assert!(Arc::ptr_eq(&before, &after));
        });
}
