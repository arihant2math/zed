//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/cargo/runconfig/RunConfigurationTest.kt

use rover_cargo::toolchain::RustChannel;
use rover_test_harness::file_tree::{FileTreeBuilder, file_tree};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::ToolchainFixture;

use super::register_toolchain_tests;

const CLASS: &str = "RunConfigurationTest";

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        CLASS,
        &[
            (
                "test application configuration",
                test_application_configuration,
            ),
            (
                "test single test configuration 1",
                test_single_test_configuration_1,
            ),
            (
                "test single bench configuration 1",
                test_single_bench_configuration_1,
            ),
            (
                "test single test configuration 2",
                test_single_test_configuration_2,
            ),
            (
                "test single bench configuration 2",
                test_single_bench_configuration_2,
            ),
            ("test mod test configuration", test_mod_test_configuration),
            ("test mod bench configuration", test_mod_bench_configuration),
            (
                "test redirect input (absolute path)",
                test_redirect_input_absolute_path,
            ),
            (
                "test redirect input (relative path)",
                test_redirect_input_relative_path,
            ),
            ("test toolchain override", test_toolchain_override),
        ],
    );
}

fn hello_manifest(it: &mut FileTreeBuilder) {
    it.toml(
        "Cargo.toml",
        r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []
        "#,
    );
}

fn test_application_configuration(fixture: &mut ToolchainFixture) {
    fixture.create(&file_tree(|it| {
        hello_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "main.rs",
                r#"
                    fn main() {
                        println!("Hello, world!");
                    }
                "#,
            );
        });
    }));
    let configuration = fixture.create_configuration("run");
    let result = fixture.execute_and_get_output(&configuration);

    assert!(result.stdout.contains("Hello, world!"));
}

fn test_single_test_configuration_1(fixture: &mut ToolchainFixture) {
    let test_project = fixture.create(&file_tree(|it| {
        hello_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "main.rs",
                r#"
                    fn main() {
                        println!("Hello, world!");
                    }

                    #[test]
                    fn foo() {
                        /*caret*/
                    }
                "#,
            );
        });
    }));
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    let configuration = fixture.create_test_run_configuration_from_context(None);
    let result = fixture.execute_and_get_output(&configuration);
    assert!(
        result
            .stdout
            .contains(r#"{ "type": "test", "event": "started", "name": "foo" }"#)
    );
}

fn test_single_bench_configuration_1(fixture: &mut ToolchainFixture) {
    if fixture.channel() != RustChannel::Nightly {
        return;
    }

    let test_project = fixture.create(&file_tree(|it| {
        hello_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "main.rs",
                r#"
                    #![feature(test)]

                    extern crate test;

                    use test::Bencher;

                    fn main() {
                        println!("Hello, world!");
                    }

                    #[bench]
                    fn foo(b: &mut Bencher) {
                        /*caret*/
                    }
                "#,
            );
        });
    }));
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    let configuration = fixture.create_bench_run_configuration_from_context(None);
    let result = fixture.execute_and_get_output(&configuration);
    assert!(
        result
            .stdout
            .contains(r#"{ "type": "test", "event": "started", "name": "foo" }"#)
    );
    assert!(
        result
            .stdout
            .contains(r#"{ "type": "bench", "name": "foo", "median": 0, "deviation": 0 }"#)
    );
}

fn test_single_test_configuration_2(fixture: &mut ToolchainFixture) {
    let test_project = fixture.create(&file_tree(|it| {
        hello_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "main.rs",
                r#"
                    fn main() {
                        println!("Hello, world!");
                    }

                    #[cfg(test)]
                    mod tests {
                        #[test]
                        fn foo() {
                            /*caret*/
                        }

                        #[test]
                        fn bar() {}
                    }
                "#,
            );
        });
    }));
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    let configuration = fixture.create_test_run_configuration_from_context(None);
    let result = fixture.execute_and_get_output(&configuration);
    assert!(
        result
            .stdout
            .contains(r#"{ "type": "test", "event": "started", "name": "tests::foo" }"#)
    );
    assert!(
        !result
            .stdout
            .contains(r#"{ "type": "test", "event": "started", "name": "tests::bar" }"#)
    );
}

fn test_single_bench_configuration_2(fixture: &mut ToolchainFixture) {
    if fixture.channel() != RustChannel::Nightly {
        return;
    }

    let test_project = fixture.create(&file_tree(|it| {
        hello_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "main.rs",
                r#"
                    #![feature(test)]

                    extern crate test;

                    fn main() {
                        println!("Hello, world!");
                    }

                    #[cfg(test)]
                    mod benches {
                        use test::Bencher;

                        #[bench]
                        fn foo(b: &mut Bencher) {
                            /*caret*/
                        }

                        #[bench]
                        fn bar(b: &mut Bencher) {}
                    }
                "#,
            );
        });
    }));
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    let configuration = fixture.create_bench_run_configuration_from_context(None);
    let result = fixture.execute_and_get_output(&configuration);
    assert!(
        result
            .stdout
            .contains(r#"{ "type": "test", "event": "started", "name": "benches::foo" }"#)
    );
    assert!(
        !result
            .stdout
            .contains(r#"{ "type": "test", "event": "started", "name": "benches::bar" }"#)
    );
    assert!(result.stdout.contains(
        r#"{ "type": "suite", "event": "ok", "passed": 0, "failed": 0, "ignored": 0, "measured": 1, "filtered_out": 1, "exec_time": "#
    ));
}

fn test_mod_test_configuration(fixture: &mut ToolchainFixture) {
    let test_project = fixture.create(&file_tree(|it| {
        hello_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "main.rs",
                r#"
                    fn main() {
                        println!("Hello, world!");
                    }

                    #[cfg(test)]
                    mod tests {
                        /*caret*/
                        #[test]
                        fn foo() {}

                        #[test]
                        fn bar() {}
                    }
                "#,
            );
        });
    }));
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    let configuration = fixture.create_test_run_configuration_from_context(None);
    let result = fixture.execute_and_get_output(&configuration);
    assert!(
        result
            .stdout
            .contains(r#"{ "type": "test", "event": "started", "name": "tests::foo" }"#)
    );
    assert!(
        result
            .stdout
            .contains(r#"{ "type": "test", "event": "started", "name": "tests::bar" }"#)
    );
}

fn test_mod_bench_configuration(fixture: &mut ToolchainFixture) {
    if fixture.channel() != RustChannel::Nightly {
        return;
    }

    let test_project = fixture.create(&file_tree(|it| {
        hello_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "main.rs",
                r#"
                    #![feature(test)]

                    extern crate test;

                    fn main() {
                        println!("Hello, world!");
                    }

                    #[cfg(test)]
                    mod benches {
                        use test::Bencher;
                        /*caret*/

                        #[bench]
                        fn foo(b: &mut Bencher) {}

                        #[bench]
                        fn bar(b: &mut Bencher) {}
                    }
                "#,
            );
        });
    }));
    fixture.configure_from_temp_project_file(test_project.file_with_caret());

    let configuration = fixture.create_bench_run_configuration_from_context(None);
    let result = fixture.execute_and_get_output(&configuration);
    assert!(
        result
            .stdout
            .contains(r#"{ "type": "test", "event": "started", "name": "benches::foo" }"#)
    );
    assert!(
        result
            .stdout
            .contains(r#"{ "type": "test", "event": "started", "name": "benches::bar" }"#)
    );
    assert!(result.stdout.contains(
        r#"{ "type": "suite", "event": "ok", "passed": 0, "failed": 0, "ignored": 0, "measured": 2, "filtered_out": 0, "exec_time": "#
    ));
}

fn redirect_input_project(fixture: &ToolchainFixture, main: &str) {
    fixture.create(&file_tree(|it| {
        hello_manifest(it);
        it.dir("src", |it| {
            it.rust("main.rs", main);
        });
        it.file(
            "in.txt",
            Some(
                r#"
                    1. aaa
                    2. bbb
                    3. ccc
                "#,
            ),
        );
    }));
}

fn test_redirect_input_absolute_path(fixture: &mut ToolchainFixture) {
    redirect_input_project(
        fixture,
        r#"
            use std::io::{self, BufRead};

            fn main() {
                let stdin = io::stdin();
                let mut iter = stdin.lock().lines();
                println!("{}", iter.next().unwrap().unwrap());
                println!("{}", iter.next().unwrap().unwrap());
            }
        "#,
    );

    let mut configuration = fixture.create_configuration("run");
    configuration.set_redirect_input(true);
    let input = configuration
        .working_directory
        .as_ref()
        .map(|it| it.join("in.txt").to_string());
    configuration.set_redirect_input_path(input);

    let result = fixture.execute_and_get_output(&configuration);
    let stdout = &result.stdout;
    assert!(stdout.contains("1. aaa"));
    assert!(stdout.contains("2. bbb"));
    assert!(!stdout.contains("3. ccc"));
}

fn test_redirect_input_relative_path(fixture: &mut ToolchainFixture) {
    redirect_input_project(
        fixture,
        r#"
            use std::io::{self, BufRead};

            fn main() {
                let stdin = io::stdin();
                let mut iter = stdin.lock().lines();
                println!("{}", iter.next().unwrap().unwrap());
                println!("{}", iter.next().unwrap().unwrap());                    }
        "#,
    );

    let mut configuration = fixture.create_configuration("run");
    configuration.set_redirect_input(true);
    configuration.set_redirect_input_path(Some("in.txt".to_owned()));

    let result = fixture.execute_and_get_output(&configuration);
    let stdout = &result.stdout;
    assert!(stdout.contains("1. aaa"));
    assert!(stdout.contains("2. bbb"));
    assert!(!stdout.contains("3. ccc"));
}

fn test_toolchain_override(fixture: &mut ToolchainFixture) {
    fixture.create(&file_tree(|it| {
        hello_manifest(it);
        it.dir("src", |it| {
            it.rust(
                "main.rs",
                r#"
                    #![feature(if_let)]

                    fn main() {
                        println!("Hello, world!");
                    }
                "#,
            );
        });
    }));
    let configuration = fixture.create_configuration("+nightly run");
    let result = fixture.execute_and_get_output(&configuration);

    assert!(result.stdout.contains("Hello, world!"));
}
