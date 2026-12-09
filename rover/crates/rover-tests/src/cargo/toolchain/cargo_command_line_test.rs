//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/toolchain/CargoCommandLineTest.kt

use rover_cargo::toolchain::CargoCommandLine;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

const WD: &str = "/my-crate";

fn command_line(arguments: &[&str]) -> CargoCommandLine {
    CargoCommandLine::with_arguments(
        "run",
        WD,
        arguments.iter().map(|it| (*it).to_owned()).collect(),
    )
}

/// The arguments after the `--`, or nothing without a `--`.
fn executable_arguments(command_line: &CargoCommandLine) -> Vec<String> {
    command_line.split_on_double_dash().1
}

/// The arguments before any `--`, intended for `cargo build`.
fn subcommand_arguments(command_line: &CargoCommandLine) -> Vec<String> {
    command_line.split_on_double_dash().0
}

fn getrunarguments_should_return_an_empty_array_if_no_arguments(_: &MethodContext<'_>) {
    let cot = command_line(&["--bin", "someproj"]);
    assert_eq!(Vec::<String>::new(), executable_arguments(&cot));
}

fn getrunarguments_should_return_an_empty_array_if_no_arguments_but_arg_indicator(
    _: &MethodContext<'_>,
) {
    let cot = command_line(&["--bin", "someproj", "--"]);
    assert_eq!(Vec::<String>::new(), executable_arguments(&cot));
}

fn getrunarguments_should_return_an_array_if_arguments(_: &MethodContext<'_>) {
    let cot = command_line(&["--bin", "someproj", "--", "arg1"]);
    assert_eq!(vec!["arg1"], executable_arguments(&cot));
}

fn getbuildarguments_should_return_build_arguments(_: &MethodContext<'_>) {
    let expected = ["--bin", "someproj"];
    let cot = command_line(&expected);
    assert_eq!(expected.to_vec(), subcommand_arguments(&cot));
}

fn getbuildarguments_should_return_build_arguments_no_arguments_but_arg_indicator(
    _: &MethodContext<'_>,
) {
    let cot = command_line(&["--bin", "someproj", "--"]);
    assert_eq!(vec!["--bin", "someproj"], subcommand_arguments(&cot));
}

fn getbuildarguments_should_return_build_arguments_only_preceding_arguments(_: &MethodContext<'_>) {
    let cot = command_line(&["--bin", "someproj", "--", "arg1"]);
    assert_eq!(vec!["--bin", "someproj"], subcommand_arguments(&cot));
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "CargoCommandLineTest",
        [
            getrunarguments_should_return_an_empty_array_if_no_arguments,
            getrunarguments_should_return_an_empty_array_if_no_arguments_but_arg_indicator,
            getrunarguments_should_return_an_array_if_arguments,
            getbuildarguments_should_return_build_arguments,
            getbuildarguments_should_return_build_arguments_no_arguments_but_arg_indicator,
            getbuildarguments_should_return_build_arguments_only_preceding_arguments
        ]
    );
}
