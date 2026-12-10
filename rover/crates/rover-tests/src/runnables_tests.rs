//! Regression tests for test runnables: test filters after `--`, parameterized and
//! macro-expanded tests, doctest filters, Cargo profiles, the build preceding a test run, and
//! test usages in Find Usages.

use std::sync::{Arc, Mutex};

use rover_base::notifications::RecordingNotificationSink;
use rover_base::openapiext::set_unit_test_mode;
use rover_base::user_data::UserDataMap;
use rover_cargo::toolchain::CargoCommandLine;
use rover_cargo::util::CargoArgsParser;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_ide::framework::find_element_at;
use rover_ide::line_markers::CargoTestRunLineMarkerContributor;
use rover_ide::runconfig::CargoTestRunState;
use rover_ide::runconfig::buildtool::get_build_configuration;
use rover_ide::runconfig::command::CargoCommandConfiguration;
use rover_ide::search::RsTestSourcesFilter;
use rover_test_harness::harness::RunConfigurationProducerTestBase;
use rover_test_harness::hooks::{
    RunConfigurationContext, RunConfigurationProducerKind, expect_hook,
};
use rover_test_harness::runconfig::producers::ProducerFixture;

use crate::engine::RoverEngine;

fn run(body: impl Fn(&mut ProducerFixture<'_>)) {
    set_unit_test_mode(true);
    RunConfigurationProducerTestBase::new()
        .hooks(Arc::new(RoverEngine::new()))
        .run_producer_test("runnables", body);
}

/// The configuration the `cargo test` producer creates at the caret of `code`, the library
/// root of the test package.
fn test_configuration(code: &str) -> Option<CargoCommandConfiguration> {
    let result = Mutex::new(None);
    run(|f| {
        f.test_project(|b| {
            b.lib("foo", "src/lib.rs", Some(code)).open();
        });
        let fixture = &*f.fixture;
        let configuration = expect_hook(fixture.hooks().run_configuration_from_context(
            fixture.db(),
            RunConfigurationContext::Caret(fixture.editor()),
            RunConfigurationProducerKind::Test,
        ));
        *result.lock().unwrap() = configuration;
    });
    result.into_inner().unwrap()
}

fn command(code: &str) -> String {
    test_configuration(code)
        .expect("a test configuration at the caret")
        .command
}

#[test]
fn test_filter_follows_double_dash() {
    assert_eq!(
        command(
            r#"
            mod tests {
                #[test]
                fn test_foo() { as/*caret*/sert!(true); }
            }
            "#
        ),
        "test --package test-package --lib -- tests::test_foo --exact"
    );
}

#[test]
fn module_filter_follows_double_dash() {
    assert_eq!(
        command(
            r#"
            mod tests/*caret*/ {
                #[test]
                fn test_foo() {}
            }
            "#
        ),
        "test --package test-package --lib -- tests"
    );
}

#[test]
fn rstest_omits_exact() {
    assert_eq!(
        command(
            r#"
            #[rstest::rstest]
            #[case(1, 2)]
            #[case(2, 3)]
            fn adds(#[case] a: i32, #[case] b: i32) { as/*caret*/sert!(a < b); }
            "#
        ),
        "test --package test-package --lib -- adds"
    );
}

#[test]
fn imported_rstest_omits_exact() {
    assert_eq!(
        command(
            r#"
            mod tests {
                #[rstest]
                fn fixture_test(/*caret*/value: u32) {}
            }
            "#
        ),
        "test --package test-package --lib -- tests::fixture_test"
    );
}

#[test]
fn test_case_omits_exact() {
    assert_eq!(
        command(
            r#"
            #[test_case(1, 2 ; "small")]
            #[test_case(10, 20 ; "large")]
            fn adds(a: i32, b: i32) { as/*caret*/sert!(a < b); }
            "#
        ),
        "test --package test-package --lib -- adds"
    );
    assert_eq!(
        command(
            r#"
            #[test_case::test_matrix([1, 2], [3, 4])]
            fn matrix(a: i32, b: i32) { as/*caret*/sert!(a < b); }
            "#
        ),
        "test --package test-package --lib -- matrix"
    );
}

#[test]
fn ignored_test_runs_ignored_tests_exactly() {
    assert_eq!(
        command(
            r#"
            #[test]
            #[ignore]
            fn slow() { as/*caret*/sert!(true); }
            "#
        ),
        "test --package test-package --lib -- slow --exact --ignored"
    );
}

const TEST_GENERATOR: &str = r#"
    macro_rules! make_tests {
        ($($name:ident),*) => { $(#[test] fn $name() {})* };
    }
"#;

#[test]
fn macro_expanded_tests_are_runnable_at_the_macro_call() {
    let code =
        format!("{TEST_GENERATOR}\nmod generated {{ make_/*caret*/tests!(first, second); }}");
    let configuration = test_configuration(&code).expect("a configuration for the macro call");
    assert_eq!(
        configuration.command,
        "test --package test-package --lib -- generated::first generated::second --exact"
    );
    assert_eq!(configuration.name, "Test make_tests! (2 tests)");

    let code = format!("{TEST_GENERATOR}\nmake_/*caret*/tests!(only);");
    let configuration = test_configuration(&code).expect("a configuration for the macro call");
    assert_eq!(
        configuration.command,
        "test --package test-package --lib -- only --exact"
    );
    assert_eq!(configuration.name, "Test only");
}

#[test]
fn macro_expanded_tests_have_a_line_marker() {
    run(|f| {
        let code = format!(
            "{TEST_GENERATOR}\nmake_tests!(first, second);\nfn not_a_test() {{ make_tests!(); }}"
        );
        f.test_project(|b| {
            b.lib("foo", "src/lib.rs", Some(&code)).open();
        });
        let db = f.fixture.db();
        let root = db.rust_syntax(f.fixture.file_id()).unwrap();
        let markers: Vec<_> = root
            .descendants_with_tokens()
            .filter_map(|element| {
                let info = CargoTestRunLineMarkerContributor.get_info(db, &element)?;
                Some((element.to_string(), info.tooltip))
            })
            .collect();
        assert_eq!(
            markers,
            [(
                "make_tests".to_owned(),
                "Test make_tests! (2 tests)".to_owned()
            )]
        );
    });
}

#[test]
fn doctest_filters_name_the_owner() {
    assert_eq!(
        command(
            r#"
            /// ```
            /// let x = 1;/*caret*/
            /// ```
            pub fn foo() {}
            "#
        ),
        "test --package test-package --doc -- foo"
    );
    assert_eq!(
        command(
            r#"
            pub mod bar {
                /// ```ignore
                /// let x = 1;/*caret*/
                /// ```
                pub fn baz() {}
            }
            "#
        ),
        "test --package test-package --doc -- bar::baz --ignored"
    );
}

#[test]
fn crate_root_doctest_filter_names_the_crate_root() {
    assert_eq!(
        command(
            r#"
            //! ```
            //! let x = 1;/*caret*/
            //! ```
            "#
        ),
        "test --package test-package --doc -- src/lib.rs"
    );
}

#[test]
fn profile_is_passed_before_test_arguments() {
    let mut configuration = test_configuration(
        r#"
        #[test]
        fn test_foo() { as/*caret*/sert!(true); }
        "#,
    )
    .unwrap();
    configuration.profile = Some("release-with-debug".to_owned());
    assert_eq!(
        configuration.cargo_arguments().unwrap(),
        [
            "test",
            "--package",
            "test-package",
            "--lib",
            "--profile",
            "release-with-debug",
            "--",
            "test_foo",
            "--exact"
        ]
    );

    configuration.command = "nextest run --package test-package -- test_foo".to_owned();
    assert_eq!(
        configuration.cargo_arguments().unwrap(),
        [
            "nextest",
            "run",
            "--package",
            "test-package",
            "--",
            "test_foo"
        ]
    );
}

#[test]
fn test_build_uses_the_options_of_the_run() {
    run(|f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some("#[test]\nfn test_foo() { as/*caret*/sert!(true); }"),
            )
            .open();
        });
        let fixture = &*f.fixture;
        let mut configuration = expect_hook(fixture.hooks().run_configuration_from_context(
            fixture.db(),
            RunConfigurationContext::Caret(fixture.editor()),
            RunConfigurationProducerKind::Test,
        ))
        .unwrap();
        configuration.command =
            "test --package test-package --lib --profile ci --features serde -- test_foo --exact"
                .to_owned();
        let build = get_build_configuration(fixture.db(), &configuration, &[]).unwrap();
        assert_eq!(
            build.command,
            "test --no-run --package test-package --lib --profile ci --features serde"
        );
        let clean = configuration.clean(fixture.db());
        let clean = clean.ok().expect("a valid configuration");
        let test_run = CargoTestRunState::new(
            fixture.db(),
            Arc::new(RecordingNotificationSink::default()),
            &UserDataMap::new(),
            configuration.clone(),
            clean.cmd.clone(),
            clean.toolchain.clone(),
        )
        .prepare_command_line(&[]);
        assert_eq!(build.env, test_run.environment_variables);
        let compile_options = |command_line: &CargoCommandLine| {
            CargoArgsParser::parse_args("test", &command_line.additional_arguments)
                .command_arguments
                .into_iter()
                .filter(|it| !matches!(it.as_str(), "--no-run" | "--no-fail-fast"))
                .collect::<Vec<_>>()
        };
        let build = build.clean(fixture.db());
        assert_eq!(
            compile_options(&build.ok().unwrap().cmd),
            compile_options(&test_run)
        );

        configuration.command = "test --package test-package --doc -- foo".to_owned();
        assert!(get_build_configuration(fixture.db(), &configuration, &[]).is_none());
    });
}

#[test]
fn test_code_is_told_from_production_code() {
    run(|f| {
        f.test_project(|b| {
            b.lib(
                "foo",
                "src/lib.rs",
                Some(
                    r#"
                    pub fn production() { helper(); }
                    fn helper() {}
                    #[cfg(test)]
                    mod tests {
                        fn util() { super::helper(); }
                        #[test]
                        fn it_works() { super::helper(); }
                    }
                    #[test]
                    fn top_level_test() { helper(); }
                    "#,
                ),
            )
            .test(
                "it",
                "tests/it.rs",
                Some("fn integration() { foo::production(); }"),
            );
        });
        let db = f.fixture.db();
        let file_id = |path: &str| db.vfs().file_id(&f.fixture.path(path)).unwrap();
        let lib = file_id("src/lib.rs");
        let test = file_id("tests/it.rs");
        let classify = |file, needle: &str, nth: usize| {
            let root = db.rust_syntax(file).unwrap();
            let text = root.to_string();
            let offset = text
                .match_indices(needle)
                .nth(nth)
                .unwrap_or_else(|| panic!("no `{needle}` #{nth}"))
                .0;
            let token = find_element_at(&root, (offset as u32).into()).unwrap();
            let node = PsiNode::<RsNode>::new(RsNode::from(token.parent().unwrap()));
            RsTestSourcesFilter::is_test_code(db, &node)
        };
        assert!(!classify(lib, "helper()", 0));
        assert!(classify(lib, "helper()", 2));
        assert!(classify(lib, "helper()", 3));
        assert!(classify(lib, "helper()", 4));
        assert!(classify(test, "production", 0));
    });
}
