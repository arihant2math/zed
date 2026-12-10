//! `cargo nextest` command lines: running the tests of `cargo test` command lines with nextest,
//! with libtest JSON output, re-running the failed tests of a run and listing test binaries.

use camino::Utf8Path;
use rover_cargo::toolchain::CargoCommandLine;
use serde::{Deserialize, Serialize};

use crate::runconfig::nextest::events::NextestTestId;
use crate::runconfig::nextest::filter::NextestFilter;

/// The tool running tests.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TestRunner {
    /// `cargo test`
    #[default]
    Cargo,
    /// `cargo nextest run`
    Nextest,
}

/// The Cargo subcommand of nextest.
pub const NEXTEST_COMMAND: &str = "nextest";

/// Enables the experimental libtest JSON output of nextest.
pub const NEXTEST_LIBTEST_JSON_ENV: &str = "NEXTEST_EXPERIMENTAL_LIBTEST_JSON";

/// The libtest JSON format with the binary metadata of nextest.
pub const LIBTEST_JSON_PLUS: &str = "libtest-json-plus";

/// The options of `cargo test` taking a value.
const CARGO_TEST_VALUE_OPTIONS: &[&str] = &[
    "--package",
    "-p",
    "--exclude",
    "--bin",
    "--test",
    "--example",
    "--bench",
    "--features",
    "-F",
    "--manifest-path",
    "--lockfile-path",
    "--target",
    "--target-dir",
    "--color",
    "--config",
    "-Z",
];

/// The options of `cargo nextest run` taking a value.
const NEXTEST_RUN_VALUE_OPTIONS: &[&str] = &[
    "--package",
    "-p",
    "--exclude",
    "--bin",
    "--test",
    "--example",
    "--bench",
    "--features",
    "-F",
    "--manifest-path",
    "--target",
    "--target-dir",
    "--color",
    "--config",
    "-Z",
    "--cargo-profile",
    "--build-jobs",
    "--profile",
    "-P",
    "--test-threads",
    "-j",
    "--retries",
    "--max-fail",
    "--success-output",
    "--failure-output",
    "--status-level",
    "--final-status-level",
    "--message-format",
    "--message-format-version",
    "--show-progress",
    "--filterset",
    "--filter-expr",
    "-E",
    "--run-ignored",
    "--partition",
    "--archive-file",
    "--workspace-remap",
    "--tool-config-file",
];

/// The options selecting tests, replaced when re-running failed tests.
const NEXTEST_FILTER_OPTIONS: &[&str] = &[
    "--filterset",
    "--filter-expr",
    "-E",
    "--run-ignored",
    "--partition",
];

/// The options of `cargo nextest run` that `cargo nextest list` does not accept.
const NEXTEST_RUN_ONLY_OPTIONS: &[&str] = &[
    "--no-fail-fast",
    "--fail-fast",
    "--no-capture",
    "--nocapture",
    "--no-tests",
    "--test-threads",
    "-j",
    "--retries",
    "--max-fail",
    "--success-output",
    "--failure-output",
    "--status-level",
    "--final-status-level",
    "--message-format",
    "--message-format-version",
    "--show-progress",
    "--hide-progress-bar",
];

/// Splits `option=value` into the option and its value.
fn split_inline_value(arg: &str) -> (&str, Option<&str>) {
    match arg.split_once('=') {
        Some((option, value)) if option.starts_with('-') => (option, Some(value)),
        _ => (arg, None),
    }
}

/// Appends `option` and its value, written inline if it was.
fn push_option(args: &mut Vec<String>, option: &str, value: Option<String>, inline: bool) {
    match value {
        Some(value) if inline => args.push(format!("{option}={value}")),
        Some(value) => {
            args.push(option.to_owned());
            args.push(value);
        }
        None => args.push(option.to_owned()),
    }
}

fn push_unique(args: &mut Vec<String>, arg: &str) {
    if !args.iter().any(|it| it == arg) {
        args.push(arg.to_owned());
    }
}

/// The `cargo nextest run` command line running the tests `command_line` runs, a `cargo test`
/// command line. The test name filters and libtest options become nextest options and a
/// filterset, e.g. `test --package http --lib tests::parses_header -- --exact` becomes
/// `nextest run --package http --lib -E test(=tests::parses_header)`.
///
/// Returns `None` for other commands and for doctests, which nextest does not run.
pub fn nextest_run_command_line(command_line: &CargoCommandLine) -> Option<CargoCommandLine> {
    if command_line.command != "test" {
        return None;
    }
    let (pre, post) = command_line.split_on_double_dash();
    let mut args = vec!["run".to_owned()];
    let mut patterns = Vec::new();

    let mut pre = pre.into_iter();
    while let Some(arg) = pre.next() {
        let (option, inline_value) = split_inline_value(&arg);
        let inline = inline_value.is_some();
        let mut value = || inline_value.map(str::to_owned).or_else(|| pre.next());
        match option {
            "--doc" => return None,
            // The Cargo profile; `--profile` selects a nextest profile.
            "--profile" => push_option(&mut args, "--cargo-profile", value(), inline),
            // The build jobs; `-j` selects the number of test threads.
            "--jobs" | "-j" => push_option(&mut args, "--build-jobs", value(), inline),
            // The build message format; `--message-format` selects the test output format.
            "--message-format" => drop(value()),
            _ if CARGO_TEST_VALUE_OPTIONS.contains(&option) => {
                push_option(&mut args, option, value(), inline);
            }
            _ if arg.starts_with('-') => args.push(arg.clone()),
            _ if arg.is_empty() => {}
            _ => patterns.push(arg.clone()),
        }
    }

    let mut exact = false;
    let mut skips = Vec::new();
    let mut run_ignored = None;
    let mut binary_args = Vec::new();
    let mut post = post.into_iter();
    while let Some(arg) = post.next() {
        let (option, inline_value) = split_inline_value(&arg);
        let inline = inline_value.is_some();
        let mut value = || inline_value.map(str::to_owned).or_else(|| post.next());
        match option {
            "--exact" => exact = true,
            "--ignored" => run_ignored = Some("only"),
            "--include-ignored" => run_ignored = Some("all"),
            "--skip" => skips.extend(value()),
            "--nocapture" | "--no-capture" => push_unique(&mut args, "--no-capture"),
            "--test-threads" => push_option(&mut args, "--test-threads", value(), inline),
            "--show-output" => args.extend(["--success-output".to_owned(), "final".to_owned()]),
            // Nextest owns the output format of the test binaries.
            "--format" | "-Z" => drop(value()),
            "--report-time" | "--quiet" | "-q" => {}
            _ if arg.starts_with('-') => binary_args.push(arg.clone()),
            _ if arg.is_empty() => {}
            _ => patterns.push(arg.clone()),
        }
    }

    if let Some(run_ignored) = run_ignored {
        args.push("--run-ignored".to_owned());
        args.push(run_ignored.to_owned());
    }
    let name_filter = |name: &String| {
        if exact {
            NextestFilter::test_equal(name)
        } else {
            NextestFilter::test_contains(name)
        }
    };
    let selected = NextestFilter::any_of(patterns.iter().map(name_filter));
    let skipped = NextestFilter::any_of(skips.iter().map(name_filter));
    let filter = match (selected, skipped) {
        (Some(selected), Some(skipped)) => Some(selected.and(!skipped)),
        (Some(selected), None) => Some(selected),
        (None, Some(skipped)) => Some(!skipped),
        (None, None) => None,
    };
    if let Some(filter) = filter {
        args.push("-E".to_owned());
        args.push(filter.to_string());
    }
    if !binary_args.is_empty() {
        args.push("--".to_owned());
        args.extend(binary_args);
    }

    Some(CargoCommandLine {
        command: NEXTEST_COMMAND.to_owned(),
        additional_arguments: args,
        ..command_line.clone()
    })
}

/// Whether `command_line` is a `cargo nextest <subcommand>` command line.
pub fn is_nextest_command_line(command_line: &CargoCommandLine, subcommand: &str) -> bool {
    command_line.command == NEXTEST_COMMAND
        && command_line
            .additional_arguments
            .first()
            .is_some_and(|it| it == subcommand)
}

/// The `cargo nextest run` command line of `command_line`, converting `cargo test`.
fn as_nextest_run(command_line: &CargoCommandLine) -> Option<CargoCommandLine> {
    if is_nextest_command_line(command_line, "run") {
        Some(command_line.clone())
    } else {
        nextest_run_command_line(command_line)
    }
}

/// Runs `command_line`, a `cargo nextest run` command line, reporting the test events in the
/// `libtest-json-plus` format on stdout and running all tests even if some fail.
pub fn with_libtest_json_output(command_line: &CargoCommandLine) -> CargoCommandLine {
    let (pre, post) = command_line.split_on_double_dash();
    let mut args = Vec::with_capacity(pre.len() + 3);
    let mut pre = pre.into_iter();
    while let Some(arg) = pre.next() {
        match split_inline_value(&arg) {
            ("--message-format" | "--message-format-version", Some(_)) => {}
            ("--message-format" | "--message-format-version", None) => drop(pre.next()),
            _ => args.push(arg),
        }
    }
    push_unique(&mut args, "--no-fail-fast");
    args.push("--message-format".to_owned());
    args.push(LIBTEST_JSON_PLUS.to_owned());
    if !post.is_empty() {
        args.push("--".to_owned());
        args.extend(post);
    }
    let mut environment_variables = command_line.environment_variables.clone();
    environment_variables
        .envs
        .insert(NEXTEST_LIBTEST_JSON_ENV.to_owned(), "1".to_owned());
    CargoCommandLine {
        additional_arguments: args,
        environment_variables,
        ..command_line.clone()
    }
}

/// The arguments of a `cargo nextest run` command line before `--`, without the options for
/// which `keep` is false and without test name filters.
fn retain_run_options(pre: Vec<String>, mut keep: impl FnMut(&str) -> bool) -> Vec<String> {
    let mut args = Vec::with_capacity(pre.len());
    let mut pre = pre.into_iter();
    while let Some(arg) = pre.next() {
        let (option, inline_value) = split_inline_value(&arg);
        if !option.starts_with('-') {
            if args.is_empty() && (option == "run" || option == "list") {
                args.push(arg);
            }
            continue;
        }
        let value = if inline_value.is_none() && NEXTEST_RUN_VALUE_OPTIONS.contains(&option) {
            pre.next()
        } else {
            None
        };
        if keep(option) {
            args.push(arg);
            args.extend(value);
        }
    }
    args
}

/// The command line re-running only `failed`, the failed tests of a run of `previous`, a
/// `cargo test` or `cargo nextest run` command line: the options of the previous run are kept,
/// its filters are replaced by a filterset selecting exactly the failed tests.
pub fn nextest_rerun_failed_command_line(
    previous: &CargoCommandLine,
    failed: &[NextestTestId],
) -> Option<CargoCommandLine> {
    let filter = NextestFilter::exactly(failed)?;
    let previous = as_nextest_run(previous)?;
    let (pre, _) = previous.split_on_double_dash();
    let mut args = retain_run_options(pre, |option| !NEXTEST_FILTER_OPTIONS.contains(&option));
    push_unique(&mut args, "--no-fail-fast");
    // A failed test was run, so it may be an ignored one.
    args.extend([
        "--run-ignored".to_owned(),
        "all".to_owned(),
        "-E".to_owned(),
        filter.to_string(),
    ]);
    Some(CargoCommandLine {
        additional_arguments: args,
        ..previous
    })
}

/// The command line re-running only `failed`, the failed tests of a run in the workspace of
/// `working_directory`, building only the packages of the tests.
pub fn nextest_rerun_failed_in(
    working_directory: &Utf8Path,
    failed: &[NextestTestId],
) -> Option<CargoCommandLine> {
    let mut args = vec!["run".to_owned()];
    let packages: Option<Vec<&str>> = failed.iter().map(NextestTestId::package_name).collect();
    let mut seen = Vec::new();
    for package in packages.unwrap_or_default() {
        if !seen.contains(&package) {
            seen.push(package);
            args.push("--package".to_owned());
            args.push(package.to_owned());
        }
    }
    let base = CargoCommandLine::with_arguments(NEXTEST_COMMAND, working_directory, args);
    nextest_rerun_failed_command_line(&base, failed)
}

/// The `cargo nextest list --message-format json` command line listing the test binaries and
/// tests `command_line`, a `cargo test` or `cargo nextest run` command line, runs.
pub fn nextest_list_command_line(command_line: &CargoCommandLine) -> Option<CargoCommandLine> {
    let run = as_nextest_run(command_line)?;
    let (pre, post) = run.split_on_double_dash();
    let mut args = retain_run_options(pre, |option| !NEXTEST_RUN_ONLY_OPTIONS.contains(&option));
    if let Some(first) = args.first_mut() {
        *first = "list".to_owned();
    }
    args.extend(["--message-format".to_owned(), "json".to_owned()]);
    if !post.is_empty() {
        args.push("--".to_owned());
        args.extend(post);
    }
    Some(CargoCommandLine {
        additional_arguments: args,
        ..run
    })
}

#[cfg(test)]
mod tests {
    use camino::Utf8PathBuf;
    use rover_cargo::util::ParametersListUtil;

    use super::*;

    fn cargo(command: &str, arguments: &str) -> CargoCommandLine {
        CargoCommandLine::with_arguments(
            command,
            Utf8PathBuf::from("/project"),
            ParametersListUtil::parse(arguments),
        )
    }

    fn nextest(arguments: &str) -> Option<Vec<String>> {
        nextest_run_command_line(&cargo("test", arguments)).map(|it| {
            assert_eq!(it.command, "nextest");
            it.additional_arguments
        })
    }

    fn args(arguments: &str) -> Vec<String> {
        ParametersListUtil::parse(arguments)
    }

    fn id(binary_id: &str, test_name: &str) -> NextestTestId {
        NextestTestId {
            binary_id: binary_id.to_owned(),
            test_name: test_name.to_owned(),
        }
    }

    #[test]
    fn runs_single_tests_by_exact_name() {
        assert_eq!(
            nextest("--package http --lib tests::parses_header -- --exact"),
            Some(args(
                "run --package http --lib -E \"test(=tests::parses_header)\""
            ))
        );
    }

    #[test]
    fn runs_modules_by_name_substring() {
        assert_eq!(
            nextest("--package http --test api client"),
            Some(args("run --package http --test api -E \"test(~client)\""))
        );
        assert_eq!(
            nextest("--package http --test api --test web \"\""),
            Some(args("run --package http --test api --test web"))
        );
    }

    #[test]
    fn translates_libtest_options() {
        assert_eq!(
            nextest("-p http --lib tests::slow -- --ignored --exact --nocapture --test-threads=2"),
            Some(args(
                "run -p http --lib --no-capture --test-threads=2 --run-ignored only -E \"test(=tests::slow)\""
            ))
        );
        assert_eq!(
            nextest("-- --include-ignored --skip slow --skip flaky a"),
            Some(args(
                "run --run-ignored all -E \"test(~a) & not (test(~slow) | test(~flaky))\""
            ))
        );
        assert_eq!(
            nextest("-- --skip slow"),
            Some(args("run -E \"not test(~slow)\""))
        );
        assert_eq!(
            nextest("-- --format=json -Z unstable-options --show-output --report-time --shuffle"),
            Some(args("run --success-output final -- --shuffle"))
        );
    }

    #[test]
    fn translates_cargo_options() {
        assert_eq!(
            nextest(
                "--profile=bench -j 4 --release --features \"a b\" --message-format json --no-fail-fast"
            ),
            Some(args(
                "run --cargo-profile=bench --build-jobs 4 --release --features \"a b\" --no-fail-fast"
            ))
        );
    }

    #[test]
    fn keeps_cargo_test_for_doctests_and_other_commands() {
        assert_eq!(nextest("--package http --doc tests"), None);
        assert_eq!(nextest_run_command_line(&cargo("bench", "--bench b")), None);
        assert_eq!(nextest_run_command_line(&cargo("run", "")), None);
    }

    #[test]
    fn keeps_the_command_line_settings() {
        let mut command_line = cargo("test", "--lib");
        command_line.toolchain = Some("nightly".to_owned());
        command_line
            .environment_variables
            .envs
            .insert("A".to_owned(), "1".to_owned());
        let nextest = nextest_run_command_line(&command_line).unwrap();
        assert_eq!(nextest.toolchain.as_deref(), Some("nightly"));
        assert_eq!(nextest.environment_variables.envs["A"], "1");
        assert_eq!(nextest.working_directory, "/project");
    }

    #[test]
    fn reports_libtest_json() {
        let command_line = with_libtest_json_output(&cargo(
            "nextest",
            "run --message-format human --lib -- --exact",
        ));
        assert_eq!(
            command_line.additional_arguments,
            args("run --lib --no-fail-fast --message-format libtest-json-plus -- --exact")
        );
        assert_eq!(
            command_line.environment_variables.envs[NEXTEST_LIBTEST_JSON_ENV],
            "1"
        );
    }

    #[test]
    fn reruns_failed_tests_with_the_previous_options() {
        let failed = [
            id("http", "tests::a"),
            id("http::api", "client::b"),
            id("http", "tests::c"),
        ];
        let previous = cargo(
            "nextest",
            "run --package http --release -E \"test(~tests)\" --run-ignored only --no-capture -- --exact",
        );
        let rerun = nextest_rerun_failed_command_line(&previous, &failed).unwrap();
        assert_eq!(
            rerun.additional_arguments,
            args(
                "run --package http --release --no-capture --no-fail-fast --run-ignored all -E \"binary_id(=http) & (test(=tests::a) | test(=tests::c)) | binary_id(=http::api) & test(=client::b)\""
            )
        );

        let previous = cargo("test", "--package http --lib tests::a -- --exact");
        let rerun = nextest_rerun_failed_command_line(&previous, &failed[..1]).unwrap();
        assert_eq!(rerun.command, "nextest");
        assert_eq!(
            rerun.additional_arguments,
            args(
                "run --package http --lib --no-fail-fast --run-ignored all -E \"binary_id(=http) & test(=tests::a)\""
            )
        );
        assert_eq!(nextest_rerun_failed_command_line(&previous, &[]), None);
    }

    #[test]
    fn reruns_failed_tests_of_a_workspace() {
        let failed = [
            id("http", "a"),
            id("http-api::bin/server", "b"),
            id("http", "c"),
        ];
        let rerun = nextest_rerun_failed_in(Utf8Path::new("/project"), &failed).unwrap();
        assert_eq!(rerun.working_directory, "/project");
        assert_eq!(
            rerun.additional_arguments,
            args(
                "run --package http --package http-api --no-fail-fast --run-ignored all -E \"binary_id(=http) & (test(=a) | test(=c)) | binary_id(=http-api::bin\\/server) & test(=b)\""
            )
        );
        let unknown = [id("", "a")];
        assert_eq!(
            nextest_rerun_failed_in(Utf8Path::new("/project"), &unknown)
                .unwrap()
                .additional_arguments,
            args("run --no-fail-fast --run-ignored all -E \"test(=a)\"")
        );
    }

    #[test]
    fn lists_the_tests_of_a_run() {
        let list = nextest_list_command_line(&cargo(
            "test",
            "--package http --lib tests::a -- --exact --nocapture --test-threads 1",
        ))
        .unwrap();
        assert_eq!(
            list.additional_arguments,
            args("list --package http --lib -E \"test(=tests::a)\" --message-format json")
        );
        let list = nextest_list_command_line(&cargo(
            "nextest",
            "run -p http --no-fail-fast --retries 2 --run-ignored all -- --exact a",
        ))
        .unwrap();
        assert_eq!(
            list.additional_arguments,
            args("list -p http --run-ignored all --message-format json -- --exact a")
        );
    }
}
