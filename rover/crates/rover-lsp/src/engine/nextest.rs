//! `cargo nextest`: the runnables of tests run with nextest, re-running the failed tests of a
//! run and the test binaries to debug.

use rover_base::cancel::CancellationToken;
use rover_base::openapiext::CommandLineExt;
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_cargo::toolchain::tools::{CargoExt, NoCargoProjectContext};
use rover_cargo::toolchain::{CargoCommandLine, EnvironmentVariablesData};
use rover_db::RoverDb;
use rover_ide::runconfig::nextest::{
    NextestDebugTarget, NextestRunSummary, NextestTestId, TestRunner, nextest_debug_targets,
    nextest_list_command_line, nextest_rerun_failed_command_line, nextest_run_command_line,
    parse_nextest_list,
};

use crate::protocol::{
    CargoRunnableArgs, DebugTarget, NextestDebugTargetsParams, NextestRerunFailedParams,
    NextestTest, Runnable, RunnableArgs,
};

/// The command line of the arguments of a runnable: `cargo [+toolchain] <command> <args>`.
pub fn command_line(args: &CargoRunnableArgs) -> Option<CargoCommandLine> {
    let mut cargo_args = args.cargo_args.iter();
    let mut command = cargo_args.next()?;
    let toolchain = match command.strip_prefix('+') {
        Some(toolchain) => {
            command = cargo_args.next()?;
            Some(toolchain.to_owned())
        }
        None => None,
    };
    let mut additional_arguments: Vec<String> = cargo_args.cloned().collect();
    if !args.executable_args.is_empty() {
        additional_arguments.push("--".to_owned());
        additional_arguments.extend(args.executable_args.iter().cloned());
    }
    Some(CargoCommandLine {
        toolchain,
        environment_variables: EnvironmentVariablesData::create(args.environment.clone(), true),
        ..CargoCommandLine::with_arguments(command.clone(), args.cwd.clone(), additional_arguments)
    })
}

/// The arguments of a runnable running `command_line`, in the workspace of `base`.
pub fn runnable_args(
    command_line: &CargoCommandLine,
    base: &CargoRunnableArgs,
) -> CargoRunnableArgs {
    let (pre, post) = command_line.split_on_double_dash();
    let cargo_args = command_line
        .toolchain
        .iter()
        .map(|toolchain| format!("+{toolchain}"))
        .chain([command_line.command.clone()])
        .chain(pre)
        .collect();
    CargoRunnableArgs {
        environment: command_line.environment_variables.envs.clone(),
        cwd: command_line.working_directory.clone(),
        override_cargo: base.override_cargo.clone(),
        workspace_root: base.workspace_root.clone(),
        cargo_args,
        executable_args: post,
    }
}

/// Runs the tests of `runnable` with `runner`. Runnables nextest cannot run, like doctests,
/// keep running with `cargo test`.
pub fn with_test_runner(runnable: Runnable, runner: TestRunner) -> Runnable {
    if runner != TestRunner::Nextest {
        return runnable;
    }
    let RunnableArgs::Cargo(args) = &runnable.args else {
        return runnable;
    };
    let Some(nextest) = command_line(args).and_then(|it| nextest_run_command_line(&it)) else {
        return runnable;
    };
    Runnable {
        args: RunnableArgs::Cargo(runnable_args(&nextest, args)),
        ..runnable
    }
}

/// The runnable re-running only the failed tests of a previous run.
pub fn rerun_failed(params: &NextestRerunFailedParams) -> Option<Runnable> {
    let mut failed: Vec<NextestTestId> = params
        .failed_tests
        .iter()
        .map(|test| NextestTestId {
            binary_id: test.binary_id.clone(),
            test_name: test.test_name.clone(),
        })
        .collect();
    if let Some(output) = &params.output {
        for test in NextestRunSummary::from_output(output).failed_tests() {
            if !failed.contains(test) {
                failed.push(test.clone());
            }
        }
    }
    let previous = command_line(&params.runnable)?;
    let rerun = nextest_rerun_failed_command_line(&previous, &failed)?;
    let label = match failed.as_slice() {
        [test] => format!("Rerun {}", test.test_name),
        tests => format!("Rerun {} failed tests", tests.len()),
    };
    Some(Runnable {
        label,
        location: None,
        args: RunnableArgs::Cargo(runnable_args(&rerun, &params.runnable)),
    })
}

/// Builds the test binaries of a runnable with `cargo nextest list` and returns the processes
/// running each of its tests.
pub fn debug_targets(
    db: &RoverDb,
    params: &NextestDebugTargetsParams,
) -> Result<Vec<DebugTarget>, String> {
    let list = command_line(&params.runnable)
        .and_then(|it| nextest_list_command_line(&it))
        .ok_or_else(|| {
            "Only tests run by `cargo test` or `cargo nextest` can be debugged".to_owned()
        })?;
    let toolchain = db
        .try_service::<RustProjectSettingsService>()
        .and_then(|settings| settings.toolchain())
        .ok_or_else(|| "No Rust toolchain".to_owned())?;
    let list = CargoCommandLine {
        emulate_terminal: false,
        ..list
    };
    let output = toolchain
        .cargo_or_wrapper(Some(&list.working_directory))
        .to_general_command_line(&NoCargoProjectContext, &list)
        .execute(&CancellationToken::never(), None, None, None)
        .map_err(|error| error.to_string())?;
    let binaries = parse_nextest_list(&output.stdout)
        .map_err(|error| format!("Unexpected output of `cargo nextest list`: {error}"))?;
    Ok(nextest_debug_targets(&binaries)
        .into_iter()
        .map(|target| debug_target(target, &params.runnable))
        .collect())
}

fn debug_target(target: NextestDebugTarget, runnable: &CargoRunnableArgs) -> DebugTarget {
    let mut environment = runnable.environment.clone();
    environment.extend(target.env);
    DebugTarget {
        label: target.label,
        test: target.test.map(|test| NextestTest {
            binary_id: test.binary_id,
            test_name: test.test_name,
        }),
        program: target.program,
        args: target.args,
        cwd: target.cwd,
        environment,
    }
}

#[cfg(test)]
mod tests {
    use indexmap::IndexMap;
    use serde_json::json;

    use super::*;

    fn runnable(cargo_args: &[&str], executable_args: &[&str]) -> Runnable {
        Runnable {
            label: "Test tests::a".to_owned(),
            location: None,
            args: RunnableArgs::Cargo(CargoRunnableArgs {
                environment: IndexMap::from([("A".to_owned(), "1".to_owned())]),
                cwd: "/w".into(),
                override_cargo: None,
                workspace_root: Some("/w".into()),
                cargo_args: cargo_args.iter().map(|it| (*it).to_owned()).collect(),
                executable_args: executable_args.iter().map(|it| (*it).to_owned()).collect(),
            }),
        }
    }

    fn cargo_args(runnable: &Runnable) -> &CargoRunnableArgs {
        match &runnable.args {
            RunnableArgs::Cargo(args) => args,
            RunnableArgs::Shell(_) => panic!("not a cargo runnable"),
        }
    }

    #[test]
    fn runs_tests_with_the_configured_runner() {
        let test = runnable(
            &["+nightly", "test", "--package", "http", "--lib", "tests::a"],
            &["--exact"],
        );
        assert_eq!(with_test_runner(test.clone(), TestRunner::Cargo), test);
        let nextest = with_test_runner(test, TestRunner::Nextest);
        let args = cargo_args(&nextest);
        assert_eq!(
            args.cargo_args,
            [
                "+nightly",
                "nextest",
                "run",
                "--package",
                "http",
                "--lib",
                "-E",
                "test(=tests::a)"
            ]
        );
        assert!(args.executable_args.is_empty());
        assert_eq!(args.environment["A"], "1");
        assert_eq!(args.cwd, "/w");
        assert_eq!(args.workspace_root.as_deref(), Some("/w".into()));
        assert_eq!(nextest.label, "Test tests::a");
    }

    #[test]
    fn keeps_runnables_nextest_cannot_run() {
        for runnable in [
            runnable(&["test", "--package", "http", "--doc", "Foo"], &[]),
            runnable(&["run", "--package", "http", "--bin", "http"], &[]),
            runnable(&["bench", "--package", "http", "--bench", "b"], &[]),
        ] {
            assert_eq!(
                with_test_runner(runnable.clone(), TestRunner::Nextest),
                runnable
            );
        }
    }

    #[test]
    fn reruns_failed_tests() {
        let previous = cargo_args(&runnable(&["test", "--package", "http", "--lib"], &[])).clone();
        let params: NextestRerunFailedParams = serde_json::from_value(json!({
            "runnable": previous,
            "failedTests": [{ "binaryId": "http", "testName": "tests::a" }],
            "output": r#"{"type":"test","event":"failed","name":"http::http$tests::b","exec_time":0.1,"stdout":""}"#,
        }))
        .unwrap();
        let rerun = rerun_failed(&params).unwrap();
        assert_eq!(rerun.label, "Rerun 2 failed tests");
        assert_eq!(
            cargo_args(&rerun).cargo_args,
            [
                "nextest",
                "run",
                "--package",
                "http",
                "--lib",
                "--no-fail-fast",
                "--run-ignored",
                "all",
                "-E",
                "binary_id(=http) & (test(=tests::a) | test(=tests::b))"
            ]
        );
        let params = NextestRerunFailedParams {
            failed_tests: Vec::new(),
            output: None,
            ..params
        };
        assert_eq!(rerun_failed(&params), None);
    }
}
