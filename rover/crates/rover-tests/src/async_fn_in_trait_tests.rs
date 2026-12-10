//! Tests for `async fn` in traits (AFIT) and `impl Trait` in trait method return types (RPITIT),
//! both stable since Rust 1.75.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_test_harness::descriptors::ProjectDescriptor;
use rover_test_harness::harness::{
    RsAnnotatorTestBase, RsCompletionTestBase, RsInspectionsTestBase, RsTypificationTestBase,
    check_by_text,
};
use rover_test_harness::hooks::{RefactoringRequest, expect_hook};
use rover_test_harness::util::trim_indent;
use smol_str::SmolStr;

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

fn typification() -> RsTypificationTestBase {
    RsTypificationTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

fn inspection(name: &str) -> RsInspectionsTestBase {
    RsInspectionsTestBase::with_inspection(name)
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .mock_rustc_version("1.75.0")
}

fn completion() -> RsCompletionTestBase {
    RsCompletionTestBase::new()
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
}

const FETCHER: &str = r#"
    use std::future::Future;

    trait Fetcher {
        async fn fetch(&self, url: &str) -> String;
        fn items(&self) -> impl Iterator<Item = u32>;
    }
"#;

#[test]
fn no_errors_on_async_fn_and_impl_trait_in_trait() {
    error_annotator("1.75.0").check_errors(&format!(
        r#"{FETCHER}
        trait Nested {{
            fn deref(&self) -> impl std::ops::Deref<Target = impl std::fmt::Display> + '_;
        }}

        struct S;

        impl Fetcher for S {{
            async fn fetch(&self, url: &str) -> String {{ url.to_owned() }}
            fn items(&self) -> impl Iterator<Item = u32> {{ vec![1, 2].into_iter() }}
        }}
    "#
    ));
}

#[test]
fn impl_trait_in_trait_is_experimental_before_rust_1_75() {
    error_annotator("1.74.0").check_errors(
        r#"
        trait Items {
            fn items(&self) -> <error descr="`impl Trait` not allowed outside of function and inherent method return types [E0562]">impl Iterator<Item = u32></error>;
        }
    "#,
    );
}

#[test]
fn impl_trait_in_trait_with_feature_on_nightly() {
    error_annotator("1.70.0-nightly").check_errors(
        r#"
        #![feature(return_position_impl_trait_in_trait)]
        trait Items {
            fn items(&self) -> impl Iterator<Item = u32>;
        }
    "#,
    );
}

#[test]
fn impl_trait_in_argument_position_of_trait_impl_is_still_forbidden() {
    error_annotator("1.75.0").check_errors(
        r#"
        trait Debug {}
        struct S;
        impl <error descr="`impl Trait` not allowed outside of function and inherent method return types [E0562]">impl Debug</error> {}
    "#,
    );
}

#[test]
fn await_on_async_trait_method_of_generic() {
    typification().test_expr(&format!(
        r#"{FETCHER}
        async fn run<F: Fetcher>(f: &F) {{
            let body = f.fetch("https://example.com").await;
            body;
          //^ String
        }}
    "#
    ));
}

#[test]
fn async_trait_method_of_generic_returns_future() {
    typification().test_expr(&format!(
        r#"{FETCHER}
        fn run<F: Fetcher>(f: &F) {{
            let future = f.fetch("https://example.com");
            future;
          //^ impl Future<Output=String>+Sized
        }}
    "#
    ));
}

#[test]
fn impl_trait_in_trait_method_of_generic() {
    typification().test_expr(&format!(
        r#"{FETCHER}
        fn run<F: Fetcher>(f: &F) {{
            let item = f.items().next();
            item;
          //^ Option<u32>
        }}
    "#
    ));
}

#[test]
fn impl_trait_in_trait_with_assoc_type_of_generic() {
    typification().test_expr(
        r#"
        trait Container {
            type Item;
            fn items(&self) -> impl Iterator<Item = Self::Item>;
        }
        fn run<C: Container<Item = u8>>(c: &C) {
            let item = c.items().next();
            item;
          //^ Option<u8>
        }
    "#,
    );
}

#[test]
fn await_on_async_trait_method_of_concrete_type() {
    typification().test_expr(&format!(
        r#"{FETCHER}
        struct S;
        impl Fetcher for S {{
            async fn fetch(&self, url: &str) -> String {{ url.to_owned() }}
            fn items(&self) -> impl Iterator<Item = u32> {{ vec![1, 2].into_iter() }}
        }}
        async fn run(s: S) {{
            let body = s.fetch("https://example.com").await;
            body;
          //^ String
        }}
    "#
    ));
}

#[test]
fn await_on_trait_method_returning_impl_future_of_generic() {
    typification().test_expr(
        r#"
        use std::future::Future;
        trait Fetcher {
            fn fetch(&self) -> impl Future<Output = String> + Send;
        }
        async fn run<F: Fetcher>(f: &F) {
            let body = f.fetch().await;
            body;
          //^ String
        }
    "#,
    );
}

#[test]
fn async_fn_implemented_by_fn_returning_impl_future() {
    inspection("RsTraitImplementationInspection").check_by_text(&format!(
        r#"{FETCHER}
        struct S;
        impl Fetcher for S {{
            fn fetch(&self, url: &str) -> impl Future<Output = String> {{
                let url = url.to_owned();
                async move {{ url }}
            }}
            fn items(&self) -> impl Iterator<Item = u32> {{ vec![1, 2].into_iter() }}
        }}
    "#
    ));
}

#[test]
fn async_fn_implemented_by_fn_returning_impl_future_type_checks() {
    inspection("RsTypeCheckInspection").check_by_text(&format!(
        r#"{FETCHER}
        struct S;
        impl Fetcher for S {{
            fn fetch(&self, url: &str) -> impl Future<Output = String> {{
                let url = url.to_owned();
                async move {{ url }}
            }}
            fn items(&self) -> impl Iterator<Item = u32> {{ vec![1, 2].into_iter() }}
        }}
        async fn run<F: Fetcher>(f: &F) -> usize {{
            let body: String = f.fetch("https://example.com").await;
            body.len() + f.items().count()
        }}
    "#
    ));
}

#[test]
fn fn_returning_impl_future_implemented_by_async_fn() {
    inspection("RsTypeCheckInspection").check_by_text(
        r#"
        use std::future::Future;
        trait Fetcher {
            fn fetch(&self) -> impl Future<Output = String> + Send;
        }
        struct S;
        impl Fetcher for S {
            async fn fetch(&self) -> String { String::new() }
        }
    "#,
    );
}

fn implement_members(before: &str, after: &str) {
    RsAnnotatorTestBase::with_annotators(&[])
        .hooks(engine())
        .descriptor(ProjectDescriptor::WithStdlib)
        .run(|fixture| {
            check_by_text(
                fixture,
                &trim_indent(before),
                &trim_indent(after),
                "main.rs",
                |fixture| {
                    let hooks = fixture.hooks().clone();
                    let request = RefactoringRequest {
                        kind: SmolStr::new("implement_members"),
                        options: serde_json::json!({ "chooser": "all" }),
                    };
                    fixture.with_editor(|db, editor| {
                        expect_hook(hooks.refactor(db, editor, &request))
                    });
                },
            );
        });
}

#[test]
fn implement_members_generates_async_fn() {
    implement_members(
        r#"
        trait Fetcher {
            async fn fetch(&self, url: &str) -> String;
            fn items(&self) -> impl Iterator<Item = u32>;
        }
        struct S;
        impl Fetcher /*caret*/for S {}
    "#,
        r#"
        trait Fetcher {
            async fn fetch(&self, url: &str) -> String;
            fn items(&self) -> impl Iterator<Item = u32>;
        }
        struct S;
        impl Fetcher for S {
            async fn fetch(&self, url: &str) -> String {
                todo!()
            }

            fn items(&self) -> impl Iterator<Item=u32> {
                todo!()
            }
        }
    "#,
    );
}

#[test]
fn complete_async_fn_member() {
    completion().do_first_completion(
        r#"
        trait Fetcher {
            async fn fetch(&self, url: &str) -> String;
        }

        impl Fetcher for () {
            /*caret*/
        }
    "#,
        r#"
        trait Fetcher {
            async fn fetch(&self, url: &str) -> String;
        }

        impl Fetcher for () {
            async fn fetch(&self, url: &str) -> String {
                todo!()/*caret*/
            }
        }
    "#,
    );
}

#[test]
fn complete_async_fn_member_after_async_keyword() {
    completion().do_first_completion(
        r#"
        trait Fetcher {
            async fn fetch(&self, url: &str) -> String;
        }

        impl Fetcher for () {
            async /*caret*/
        }
    "#,
        r#"
        trait Fetcher {
            async fn fetch(&self, url: &str) -> String;
        }

        impl Fetcher for () {
            async fn fetch(&self, url: &str) -> String {
                todo!()/*caret*/
            }
        }
    "#,
    );
}

#[test]
fn complete_async_fn_member_after_async_fn_keywords() {
    completion().do_first_completion(
        r#"
        trait Fetcher {
            async fn fetch(&self, url: &str) -> String;
        }

        impl Fetcher for () {
            async fn /*caret*/
        }
    "#,
        r#"
        trait Fetcher {
            async fn fetch(&self, url: &str) -> String;
        }

        impl Fetcher for () {
            async fn fetch(&self, url: &str) -> String {
                todo!()/*caret*/
            }
        }
    "#,
    );
}

#[test]
fn complete_async_fn_member_after_fn_keyword() {
    completion().do_first_completion(
        r#"
        trait Fetcher {
            async fn fetch(&self, url: &str) -> String;
        }

        impl Fetcher for () {
            fn /*caret*/
        }
    "#,
        r#"
        trait Fetcher {
            async fn fetch(&self, url: &str) -> String;
        }

        impl Fetcher for () {
            async fn fetch(&self, url: &str) -> String {
                todo!()/*caret*/
            }
        }
    "#,
    );
}

#[test]
fn complete_only_async_members_after_async_keyword() {
    completion().do_first_completion(
        r#"
        trait Fetcher {
            fn items(&self) -> u32;
            async fn fetch(&self) -> String;
        }

        impl Fetcher for () {
            async /*caret*/
        }
    "#,
        r#"
        trait Fetcher {
            fn items(&self) -> u32;
            async fn fetch(&self) -> String;
        }

        impl Fetcher for () {
            async fn fetch(&self) -> String {
                todo!()/*caret*/
            }
        }
    "#,
    );
}

#[test]
fn complete_sync_and_async_members_after_fn_keyword() {
    completion().check_contains_completion_prefixes(
        &["items(&self) -> u32", "fetch(&self) -> String"],
        r#"
        trait Fetcher {
            fn items(&self) -> u32;
            async fn fetch(&self) -> String;
        }

        impl Fetcher for () {
            fn /*caret*/
        }
    "#,
    );
}
