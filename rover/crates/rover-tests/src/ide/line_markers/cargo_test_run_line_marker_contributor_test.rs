//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/lineMarkers/CargoTestRunLineMarkerContributorTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/lineMarkers/CargoBenchRunLineMarkerContributorTest.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_ide::line_markers::cargo_executable_run_line_marker_contributor::RunLineMarkerIcon;
use rover_ide::line_markers::cargo_test_run_line_marker_contributor::CargoTestRunLineMarkerContributor;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsFunction, RsModItem};
use rover_test_harness::harness::RsLineMarkerProviderTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

fn base(ctx: &MethodContext<'_>) -> RsLineMarkerProviderTestBase {
    RsLineMarkerProviderTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
}

fn test_mod_decl(ctx: &MethodContext<'_>) {
    base(ctx).do_test_by_file_tree("lib.rs", |b| {
        b.rust(
            "tests.rs",
            r#"
            #[test]
            fn test() {}
        "#,
        );
        b.rust("no_tests.rs", "");
        b.rust(
            "lib.rs",
            r#"
            mod tests; // - Test lib::tests
            mod no_tests;
        "#,
        );
    });
}

fn test_tests_in_dependency(ctx: &MethodContext<'_>) {
    base(ctx).do_test_by_file_tree("dep-lib/lib.rs", |b| {
        b.dir("dep-lib", |b| {
            b.rust(
                "lib.rs",
                r#"
                /// ```
                /// let a = 5;
                /// ```
                fn foo() {}
                #[test]
                fn test() {}
            "#,
            );
        });
    });
}

fn test_bench_mod_decl(ctx: &MethodContext<'_>) {
    base(ctx).do_test_by_file_tree("lib.rs", |b| {
        b.rust(
            "tests.rs",
            r#"
            #[bench]
            fn bench() {}
        "#,
        );
        b.rust("no_tests.rs", "");
        b.rust(
            "lib.rs",
            r#"
            mod tests; // - Bench lib::tests
            mod no_tests;
        "#,
        );
    });
}

/// `checkElement<E>(code) { callback }`: `callback` on the first strict descendant `E` of the
/// non-physical file `main.rs` with the text `code`.
fn check_element<E: AstNode>(
    ctx: &MethodContext<'_>,
    code: &str,
    callback: impl Fn(&RoverDb, PsiNode<RsNode>),
) {
    ctx.run(|fixture| {
        let file = RsPsiFactory::new().create_file(code);
        let db = fixture.db();
        let element = file
            .syntax_node(db)
            .syntax()
            .descendants()
            .skip(1)
            .find(|it| E::can_cast(it.kind()))
            .unwrap_or_else(|| panic!("No {} in\n{code}", std::any::type_name::<E>()));
        callback(db, PsiNode::new(RsNode::from(element)));
    });
}

fn test_show_a_test_mark_as_default_for_test_function(ctx: &MethodContext<'_>) {
    check_element::<RsFunction>(
        ctx,
        r#"
        #[test]
        fn test() {}
    "#,
        |db, it| {
            let icon = CargoTestRunLineMarkerContributor::get_test_state_icon(db, &it);
            assert_eq!(Some(RunLineMarkerIcon::Test), icon);
        },
    );
}

fn test_show_a_test_mark_as_default_for_mod(ctx: &MethodContext<'_>) {
    check_element::<RsModItem>(
        ctx,
        r#"
        mod tests {
            #[test]
            fn test() {}
        }
    "#,
        |db, it| {
            let icon = CargoTestRunLineMarkerContributor::get_test_state_icon(db, &it);
            assert_eq!(Some(RunLineMarkerIcon::Test), icon);
        },
    );
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "CargoTestRunLineMarkerContributorTest",
        "test show a test mark as default for test function",
        test_show_a_test_mark_as_default_for_test_function,
    );
    runner.register_ported(
        "CargoTestRunLineMarkerContributorTest",
        "test show a test mark as default for mod",
        test_show_a_test_mark_as_default_for_mod,
    );
    runner.register_ported(
        "CargoTestRunLineMarkerContributorTest",
        "test mod decl",
        test_mod_decl,
    );
    runner.register_ported(
        "CargoTestRunLineMarkerContributorTest",
        "test tests in dependency",
        test_tests_in_dependency,
    );
    runner.register_ported(
        "CargoBenchRunLineMarkerContributorTest",
        "test mod decl",
        test_bench_mod_decl,
    );
}
