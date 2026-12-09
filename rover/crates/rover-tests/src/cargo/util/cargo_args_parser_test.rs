//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/util/CargoArgsParserTest.kt

use rover_cargo::util::cargo_args_parser::{CargoArgsParser, ParsedCargoArgs};
use rover_cargo::util::parameters_list_util::ParametersListUtil;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// `(command, additionalArguments, expectedCommandArguments, expectedExecutableArguments)`.
const DATA: &[(&str, &str, &str, &str)] = &[
    ("run", "a", "", "a"),
    ("run", "a b", "", "a b"),
    ("run", "-- a b", "", "a b"),
    ("run", "a -- b", "", "a -- b"),
    ("run", "a -- -- b", "", "a -- -- b"),
    ("run", "-- -- a", "", "-- a"),
    ("run", "--bin a", "--bin a", ""),
    ("run", "--bin a b", "--bin a", "b"),
    ("run", "--test a", "--test", "a"),
    ("run", "-F a b", "-F a b", ""),
    ("run", "--features a b", "--features a b", ""),
    ("run", "--qwe a", "--qwe", "a"),
    ("run", "--color always", "--color always", ""),
    ("run", "--profile debuginfo", "--profile debuginfo", ""),
    ("run", "--config KEY=VALUE", "--config KEY=VALUE", ""),
    ("test", "a", "a", "a"),
    ("test", "a b", "a b", "b"),
    ("test", "-- a b", "", "a b"),
    ("test", "a -- b", "a", "a b"),
    ("test", "a -- -- b", "a", "a -- b"),
    ("test", "-- -- a", "", "-- a"),
    ("test", "--bin a", "--bin a", ""),
    ("test", "--test a", "--test a", ""),
    ("test", "--bin a b", "--bin a b", "b"),
    ("test", "-F a b", "-F a b", ""),
    ("test", "--features a b", "--features a b", ""),
    ("test", "--qwe a", "--qwe a", "a"),
    ("test", "--color always", "--color always", ""),
    ("test", "--profile debuginfo", "--profile debuginfo", ""),
    ("test", "--config KEY=VALUE", "--config KEY=VALUE", ""),
];

fn test(_: &MethodContext<'_>) {
    for (index, &(command, additional, expected_command, expected_executable)) in
        DATA.iter().enumerate()
    {
        assert_eq!(
            ParsedCargoArgs {
                command_arguments: ParametersListUtil::parse(expected_command),
                executable_arguments: ParametersListUtil::parse(expected_executable),
            },
            CargoArgsParser::parse_args(command, &ParametersListUtil::parse(additional)),
            "{index}: {command}"
        );
    }
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(runner, "CargoArgsParserTest", [test]);
}
