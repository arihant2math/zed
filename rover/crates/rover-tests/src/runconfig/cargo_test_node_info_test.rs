//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/cargo/runconfig/test/CargoTestNodeInfoTest.kt

use rover_cargo::toolchain::RustChannel;
use rover_test_harness::file_tree::FileTreeBuilder;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::runconfig::{TestProxy, TestTree};
use rover_test_harness::toolchain::{RsWithToolchainTestBase, ToolchainFixture};
use rover_test_harness::util::trim_indent;

use super::register_toolchain_tests;

const CLASS: &str = "CargoTestNodeInfoTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkErrors", check_errors_driver);
    runner.register(CLASS, "checkOutput", check_output_driver);
    register_toolchain_tests(
        runner,
        CLASS,
        &[
            ("test root output", test_root_output),
            ("test root output (no tests)", test_root_output_no_tests),
            ("test bench output", test_bench_output),
        ],
    );
}

/// The compared values of a failed `assert_eq!`, `Diff`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Diff {
    expected: String,
    actual: String,
}

/// `checkErrors(testFnText, message, diff = null, shouldPass = false)`.
fn check_errors_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let test_fn_text = call.string(0)?.to_owned();
    let message = call.string(1)?.to_owned();
    let diff = match call
        .positional()
        .get(2)
        .copied()
        .or_else(|| call.named("diff"))
    {
        Some(Arg::Call { callee, args }) if callee == "Diff" => {
            let string = |index: usize| {
                args.get(index)
                    .and_then(Arg::as_str)
                    .map(str::to_owned)
                    .ok_or_else(|| Unsupported::new("`Diff` needs two strings"))
            };
            Some(Diff {
                expected: string(0)?,
                actual: string(1)?,
            })
        }
        Some(Arg::Literal { value }) if value.is_null() => None,
        Some(other) => return Err(Unsupported::new(format!("unknown diff {other:?}"))),
        None => None,
    };
    let should_pass = should_pass(ctx, 3)?.unwrap_or(false);
    RsWithToolchainTestBase::new(ctx.base())
        .run(|fixture| check_errors(fixture, &test_fn_text, &message, diff.as_ref(), should_pass));
    Ok(())
}

/// `checkOutput(testFnText, output, shouldPass = true)`.
fn check_output_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let test_fn_text = call.string(0)?.to_owned();
    let output = call.string(1)?.to_owned();
    let should_pass = should_pass(ctx, 2)?.unwrap_or(true);
    RsWithToolchainTestBase::new(ctx.base())
        .run(|fixture| check_output(fixture, &test_fn_text, &output, should_pass));
    Ok(())
}

/// The `shouldPass` argument, named or at `position`.
fn should_pass(ctx: &DriverContext<'_>, position: usize) -> Result<Option<bool>, Unsupported> {
    let call = ctx.call;
    match call
        .named("shouldPass")
        .or_else(|| call.positional().get(position).copied())
    {
        Some(arg) => arg
            .as_bool()
            .map(Some)
            .ok_or_else(|| Unsupported::new(format!("unknown `shouldPass` {arg:?}"))),
        None => Ok(None),
    }
}

fn sandbox_manifest(it: &mut FileTreeBuilder) {
    it.toml(
        "Cargo.toml",
        r#"
            [package]
            name = "sandbox"
            version = "0.1.0"
            authors = []
        "#,
    );
}

/// The output of a node, `AbstractTestProxy.output` printed with `MockPrinter`: everything
/// before the first `thread`.
fn output(test: TestProxy<'_>) -> String {
    let printed = test.printed_text();
    match printed.find("thread") {
        Some(index) => printed[..index].to_owned(),
        None => printed,
    }
}

fn test_root_output(fixture: &mut ToolchainFixture) {
    let test_project = fixture.build_project(|it| {
        sandbox_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "lib.rs",
                r#"
                    #[test]
                    fn test() {
                        /*caret*/
                        let x = 42;
                    }
                "#,
            );
        });
    });

    fixture.configure_from_temp_project_file(test_project.file_with_caret());
    let mut configuration = fixture.create_test_run_configuration_from_context(None);
    configuration.command.push_str(" --unknown");
    let tree = fixture.execute_and_get_test_root(&configuration);
    let root = tree.root();
    let root_output = output(root);
    assert!(root_output.contains("Testing started"));
    assert!(root_output.contains("warning: unused variable: `x`"));
    assert!(root_output.contains("Finished"));
    assert!(root_output.contains("Running"));
    assert!(root_output.contains("error: Unrecognized option: 'unknown'"));
    assert!(root_output.contains("Process finished"));
    assert!(!root.is_tests_reporter_attached());
}

fn test_root_output_no_tests(fixture: &mut ToolchainFixture) {
    let test_project = fixture.build_project(|it| {
        sandbox_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "lib.rs",
                r#"
                    #[cfg(tests)] // typo
                    mod tests {
                        #[test]
                        fn test() {
                            /*caret*/
                            let x = 42;
                        }
                    }
                "#,
            );
        });
    });

    fixture.configure_from_temp_project_file(test_project.file_with_caret());
    let configuration = fixture.create_test_run_configuration_from_context(None);
    let tree = fixture.execute_and_get_test_root(&configuration);
    let root = tree.root();
    let root_output = output(root);
    assert!(root_output.contains("Testing started"));
    assert!(!root_output.contains("warning: unused variable: `x`"));
    assert!(root_output.contains("Finished"));
    assert!(root_output.contains("Running"));
    assert!(root_output.contains("Process finished"));
    assert!(root.is_tests_reporter_attached());
}

fn test_bench_output(fixture: &mut ToolchainFixture) {
    if fixture.channel() != RustChannel::Nightly {
        return;
    }

    let test_project = fixture.build_project(|it| {
        sandbox_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "main.rs",
                r#"
                    #![feature(test)]

                    extern crate test;

                    use test::Bencher;

                    #[bench]
                    fn bench(b: &mut Bencher) {
                        /*caret*/
                    }
                "#,
            );
        });
    });
    fixture.configure_from_temp_project_file(test_project.file_with_caret());
    let configuration = fixture.create_bench_run_configuration_from_context(None);
    let tree = fixture.execute_and_get_test_root(&configuration);
    let test_node = tree.root().find_test_by_name("sandbox::bench");
    assert_eq!("0 ns/iter (+/- 0)\n", output(test_node));
}

#[track_caller]
fn check_errors(
    fixture: &mut ToolchainFixture,
    test_fn_text: &str,
    message: &str,
    diff: Option<&Diff>,
    should_pass: bool,
) {
    let tree = test_tree(fixture, test_fn_text);
    let test_node = test_node(&tree, should_pass);
    assert_eq!(
        Some(trim_indent(message).as_str()),
        test_node.error_message().map(str::trim_end)
    );
    if let Some(diff) = diff {
        let diff_provider = test_node
            .diff_viewer_provider()
            .expect("Diff should be not null");
        assert_eq!(diff.actual, diff_provider.left);
        assert_eq!(diff.expected, diff_provider.right);
    }
}

#[track_caller]
fn check_output(
    fixture: &mut ToolchainFixture,
    test_fn_text: &str,
    expected: &str,
    should_pass: bool,
) {
    let tree = test_tree(fixture, test_fn_text);
    let test_node = test_node(&tree, should_pass);
    assert_eq!(trim_indent(expected), trim_indent(&output(test_node)));
}

/// Runs the test `sandbox::test` with the body `test_fn_text`, `getTestNode`.
#[track_caller]
fn test_tree(fixture: &mut ToolchainFixture, test_fn_text: &str) -> TestTree {
    let main = format!(
        r#"
            #[test]
            fn test() {{/*caret*/
                {test_fn_text}
            }}
        "#
    );
    let test_project = fixture.build_project(|it| {
        sandbox_manifest(it);
        it.dir("src", |it| {
            it.rust("main.rs", &main);
        });
    });
    fixture.configure_from_temp_project_file(test_project.file_with_caret());
    let configuration = fixture.create_test_run_configuration_from_context(None);
    fixture.execute_and_get_test_root(&configuration)
}

#[track_caller]
fn test_node(tree: &TestTree, should_pass: bool) -> TestProxy<'_> {
    let test_node = tree.root().find_test_by_name("sandbox::test");
    assert_eq!(
        should_pass,
        test_node.is_passed(),
        "Test should {}",
        if should_pass { "pass" } else { "fail" }
    );
    test_node
}
