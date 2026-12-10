//! Regression tests for async closures and the `AsyncFn`, `AsyncFnMut` and `AsyncFnOnce` traits.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_cargo::project::workspace::Edition;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_ide::framework::find_element_at;
use rover_ide::structure::rs_breadcrumbs_info_provider::RsBreadcrumbsInfoProvider;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::harness::{
    RsAnnotatorTestBase, RsFoldingTestBase, RsInspectionsTestBase, RsTypificationTestBase,
};
use rover_test_harness::util::trim_indent;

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

#[test]
fn closure_param_inferred_from_async_fn_bound() {
    typification().test_expr(
        r#"
        async fn call_twice<F: AsyncFn(i32) -> i32>(f: F) -> i32 {
            f(1).await + f(2).await
        }
        async fn demo(offset: i32) -> i32 {
            call_twice(async |x| { x; x + offset }).await
        }                        //^ i32
    "#,
    );
}

#[test]
fn async_fn_bound_call_is_future() {
    typification().test_expr(
        r#"
        async fn call<F: AsyncFn(i32) -> String>(f: F) {
            let s = f(1).await;
            s;
          //^ String
        }
    "#,
    );
}

#[test]
fn async_closure_call() {
    typification().test_expr(
        r#"
        async fn f() {
            let c = async |x: i32| x + 1;
            let r = c(1).await;
            r;
          //^ i32
        }
    "#,
    );
}

#[test]
fn impl_async_fn_call() {
    typification().test_expr(
        r#"
        async fn f(g: impl AsyncFnOnce(u8) -> u64) {
            let r = g(1).await;
            r;
          //^ u64
        }
    "#,
    );
}

#[test]
fn async_closure_with_body_block() {
    typification().test_expr(
        r#"
        async fn call<F: AsyncFnMut(String) -> usize>(mut f: F) -> usize { f(String::new()).await }
        async fn demo() -> usize {
            call(async move |s| { s.len() }).await
        }                       //^ String
    "#,
    );
}

#[test]
fn async_fn_item_implements_async_fn() {
    typification().test_expr(
        r#"
        async fn call<F: AsyncFnOnce(i32) -> R, R>(f: F) -> R { f(1).await }
        async fn double(x: i32) -> i32 { x * 2 }
        async fn demo() {
            let r = call(double).await;
            r;
          //^ i32
        }
    "#,
    );
}

#[test]
fn closure_returning_future_implements_async_fn() {
    typification().test_expr(
        r#"
        async fn call<F: AsyncFnOnce(i32) -> R, R>(f: F) -> R { f(1).await }
        async fn demo() {
            let r = call(|x| async move { x as u64 }).await;
            r;
          //^ u64
        }
    "#,
    );
}

#[test]
fn trait_bounds() {
    RsInspectionsTestBase::with_inspection("RsTypeCheckInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .edition(Edition::Edition2024)
        .check_by_text(
            r#"
        async fn call_twice<F: AsyncFn(i32) -> i32>(f: F) -> i32 {
            f(1).await + f(2).await
        }
        async fn double(x: i32) -> i32 { x * 2 }
        async fn demo(offset: i32) -> i32 {
            call_twice(async |x| x + offset).await
                + call_twice(double).await
                + call_twice(|x| async move { x }).await
        }
    "#,
        );
}

#[test]
fn no_e0708_e0658_or_e0618() {
    RsAnnotatorTestBase::with_annotators(&["RsErrorAnnotator", "RsSyntaxErrorsAnnotator"])
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .edition(Edition::Edition2024)
        .check_errors(
            r#"
        async fn call_twice<F: AsyncFn(i32) -> i32>(f: F) -> i32 {
            f(1).await + f(2).await
        }
        async fn demo(offset: i32) -> i32 {
            call_twice(async |x| x + offset).await
        }
    "#,
        );
}

#[test]
fn no_type_errors_on_async_fn_calls() {
    RsInspectionsTestBase::with_inspection("RsTypeCheckInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .edition(Edition::Edition2024)
        .check_by_text(
            r#"
        async fn call_twice<F: AsyncFn(i32) -> i32>(f: F) -> i32 {
            f(1).await + f(2).await
        }
        async fn demo(offset: i32) -> i32 {
            call_twice(async |x| x + offset).await
        }
    "#,
        );
}

#[test]
fn no_use_of_moved_value_on_fn_calls() {
    RsInspectionsTestBase::with_inspection("RsBorrowCheckerInspection")
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .edition(Edition::Edition2024)
        .experimental_feature("org.rust.mir.move-analysis", true)
        .check_by_text(
            r#"
        async fn call_twice<F: AsyncFn(i32) -> i32>(f: F) -> i32 {
            f(1).await + f(2).await
        }
        async fn call_twice_mut<F: AsyncFnMut(i32) -> i32>(mut f: F) -> i32 {
            f(1).await + f(2).await
        }
        fn call_twice_sync<F: Fn(i32) -> i32>(f: F) -> i32 {
            f(1) + f(2)
        }
        fn call_twice_sync_once<F: FnOnce(i32) -> i32>(f: F) -> i32 {
            f(1) + <error descr="Use of moved value [E0382]">f</error>(2)
        }
        async fn captures(s: String) -> usize {
            let c = async || s.len();
            c().await + c().await
        }
        async fn moved(s: String) {
            drop(s);
            drop(<error descr="Use of moved value [E0382]">s</error>);
        }
    "#,
        );
}

#[test]
fn async_move_closure_breadcrumbs() {
    RsTestBase::new().hooks(engine()).run(|fixture| {
        fixture.inline_main(&trim_indent(
            r#"
            fn main() {
                let a = async move || {/*caret*/};
                let b = async |x: i32| { x };
            }
        "#,
        ));
        let db = fixture.db();
        let token = db
            .rust_syntax(fixture.file_id())
            .and_then(|root| find_element_at(&root, fixture.caret_offset()))
            .expect("a token at the caret");
        let provider = RsBreadcrumbsInfoProvider;
        let crumbs: Vec<String> = token
            .parent_ancestors()
            .map(|node| PsiNode::new(RsNode::from(node)))
            .filter(|element| provider.accept_element(db, element))
            .map(|element| provider.get_element_info(db, &element))
            .collect();
        assert_eq!(crumbs, ["async move || {...}", "main()"]);
    });
}

#[test]
fn async_closure_folding() {
    RsFoldingTestBase::new().hooks(engine()).check_by_text(
        r#"fn main() <fold text='{...}'>{
    let a = async move || <fold text='{...}'>{
        1
    }</fold>;
    let b = async <fold text='(...)'>|x: i32|</fold> <fold text='{...}'>{
        x
    }</fold>;
}</fold>
"#,
    );
}
