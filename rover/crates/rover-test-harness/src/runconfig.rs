//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/cargo/runconfig/RunConfigurationTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/cargo/runconfig/utils.kt
//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/cargo/runconfig/test/CargoTestRunnerTestBase.kt
//!
//! Running Cargo commands of run configurations in toolchain tests: creating configurations
//! from the context, executing them and inspecting their output and test tree.

pub mod build;
pub mod producers;
pub mod test_tree;

use std::sync::LazyLock;

use regex::Regex;
use rover_base::ids::FileId;
use rover_base::openapiext::ProcessOutput;
use rover_ide::runconfig::command::CargoCommandConfiguration;

use crate::hooks::{
    ExecutionEvent, ExecutionOutcome, ProcessTextKind, RunConfigurationContext,
    RunConfigurationProducerKind, expect_hook,
};
use crate::toolchain::ToolchainFixture;

pub use self::test_tree::{TestProxy, TestTree};

static ANSI_ESCAPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]|\x1b[@-Z\\-_]").expect("invariant: valid regex")
});

/// How running a configuration went, `TestExecutionResult`.
#[derive(Debug, Clone)]
pub struct TestExecutionResult {
    /// The output captured with the ANSI escapes removed; `None` if the process did not start.
    pub output: Option<ProcessOutput>,
    /// The test tree of the test console, if the run was shown in one.
    pub test_tree: Option<TestTree>,
    /// Why the process did not start, `processNotStarted`.
    pub not_started_cause: Option<String>,
}

impl TestExecutionResult {
    fn new(outcome: ExecutionOutcome) -> TestExecutionResult {
        match outcome {
            ExecutionOutcome::NotStarted { cause } => TestExecutionResult {
                output: None,
                test_tree: None,
                not_started_cause: cause,
            },
            ExecutionOutcome::Terminated {
                test_console,
                events,
                exit_code,
            } => TestExecutionResult {
                output: Some(capture_output(&events, exit_code)),
                test_tree: test_console.then(|| TestTree::from_events(&events)),
                not_started_cause: None,
            },
        }
    }
}

/// The output of a process as seen by `AnsiAwareCapturingProcessAdapter`: everything but
/// stderr counts as stdout.
fn capture_output(events: &[ExecutionEvent], exit_code: i32) -> ProcessOutput {
    let mut output = ProcessOutput {
        exit_code,
        ..ProcessOutput::default()
    };
    for event in events {
        let (ExecutionEvent::Text { text, kind } | ExecutionEvent::ConvertedText { text, kind }) =
            event
        else {
            continue;
        };
        let text = ANSI_ESCAPE.replace_all(text, "");
        match kind {
            ProcessTextKind::Stderr => output.stderr.push_str(&text),
            ProcessTextKind::Stdout | ProcessTextKind::System => output.stdout.push_str(&text),
        }
    }
    output
}

impl ToolchainFixture {
    /// `createConfiguration(command)`: a configuration of the Cargo command type.
    pub fn create_configuration(&self, command: &str) -> CargoCommandConfiguration {
        let mut configuration = CargoCommandConfiguration::new(self.db(), "Cargo");
        configuration.command = command.to_owned();
        configuration
    }

    /// `createExecutableRunConfigurationFromContext(location)`: from the file or directory
    /// `location`, or the caret of the editor.
    #[track_caller]
    pub fn create_executable_run_configuration_from_context(
        &self,
        location: Option<FileId>,
    ) -> CargoCommandConfiguration {
        self.create_run_configuration_from_context(
            RunConfigurationProducerKind::Executable,
            location,
        )
    }

    /// `createTestRunConfigurationFromContext(location)`.
    #[track_caller]
    pub fn create_test_run_configuration_from_context(
        &self,
        location: Option<FileId>,
    ) -> CargoCommandConfiguration {
        self.create_run_configuration_from_context(RunConfigurationProducerKind::Test, location)
    }

    /// `createBenchRunConfigurationFromContext(location)`.
    #[track_caller]
    pub fn create_bench_run_configuration_from_context(
        &self,
        location: Option<FileId>,
    ) -> CargoCommandConfiguration {
        self.create_run_configuration_from_context(RunConfigurationProducerKind::Bench, location)
    }

    /// `createRunnerAndConfigurationSettingsFromContext(producer, location)`: the configuration
    /// `producer` creates from the file or directory `location`, or the caret of the editor.
    #[track_caller]
    pub fn create_run_configuration_from_context(
        &self,
        producer: RunConfigurationProducerKind,
        location: Option<FileId>,
    ) -> CargoCommandConfiguration {
        let context = match location {
            Some(file) => RunConfigurationContext::Location(file),
            None => RunConfigurationContext::Caret(self.editor()),
        };
        expect_hook(
            self.hooks()
                .run_configuration_from_context(self.db(), context, producer),
        )
        .expect("Can't create run configuration settings")
    }

    /// `execute(configuration)`: runs the configuration and waits for its process to end.
    #[track_caller]
    pub fn execute(&self, configuration: &CargoCommandConfiguration) -> TestExecutionResult {
        self.save_all_documents();
        TestExecutionResult::new(expect_hook(
            self.hooks()
                .execute_run_configuration(self.db(), configuration),
        ))
    }

    /// `executeAndGetOutput(configuration)`.
    #[track_caller]
    pub fn execute_and_get_output(
        &self,
        configuration: &CargoCommandConfiguration,
    ) -> ProcessOutput {
        self.execute(configuration)
            .output
            .expect("Process failed to start")
    }

    /// `CargoTestRunnerTestBase.executeAndGetTestRoot(configuration)`: the test tree of the
    /// run; [`TestTree::root`] is `testsRootNode`.
    #[track_caller]
    pub fn execute_and_get_test_root(&self, configuration: &CargoCommandConfiguration) -> TestTree {
        self.execute(configuration)
            .test_tree
            .expect("Failed to get test execution console")
    }

    /// Where the test tree node `test` navigates to:
    /// `test.getLocation(project, allScope).openFileDescriptor`.
    #[track_caller]
    pub fn test_location(
        &self,
        test: TestProxy<'_>,
    ) -> Option<(FileId, rover_base::text::TextSize)> {
        let url = test.location_url()?;
        expect_hook(self.hooks().test_location(self.db(), url))
    }
}
