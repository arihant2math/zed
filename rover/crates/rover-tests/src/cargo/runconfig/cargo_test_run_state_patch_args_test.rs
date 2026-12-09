//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/CargoTestRunStatePatchArgsTest.kt

use rover_cargo::toolchain::CargoCommandLine;
use rover_cargo::util::parameters_list_util::ParametersListUtil;
use rover_ide::runconfig::cargo_test_run_state::CargoTestRunState;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

/// The parameters of the test class: the arguments and how they are patched.
const DATA: [(&str, &str); 9] = [
    (
        "",
        "--no-fail-fast -- --format=json -Z unstable-options --show-output",
    ),
    (
        "foo",
        "foo --no-fail-fast -- --format=json -Z unstable-options --show-output",
    ),
    (
        "foo bar",
        "foo bar --no-fail-fast -- --format=json -Z unstable-options --show-output",
    ),
    (
        "--",
        "--no-fail-fast -- --format=json -Z unstable-options --show-output",
    ),
    (
        "-- -Z unstable-options",
        "--no-fail-fast -- --format=json -Z unstable-options --show-output",
    ),
    (
        "-- --format=json",
        "--no-fail-fast -- --format=json -Z unstable-options --show-output",
    ),
    (
        "-- --format json",
        "--no-fail-fast -- --format json -Z unstable-options --show-output",
    ),
    (
        "-- --format pretty",
        "--no-fail-fast -- --format json -Z unstable-options --show-output",
    ),
    (
        "-- --format=pretty",
        "--no-fail-fast -- --format=json -Z unstable-options --show-output",
    ),
];

fn test(_: &MethodContext<'_>) {
    for (input, expected) in DATA {
        let command_line =
            CargoCommandLine::with_arguments("run", "/my-crate", ParametersListUtil::parse(input));
        assert_eq!(
            ParametersListUtil::parse(expected),
            CargoTestRunState::patch_args(&command_line),
            "{input}"
        );
    }
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported("CargoTestRunStatePatchArgsTest", "test", test);
}
