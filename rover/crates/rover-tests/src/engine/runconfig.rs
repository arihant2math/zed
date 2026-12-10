//! Run configurations: creating them from the context with the producers, and running their
//! Cargo commands the way the IDE does, with the test console for test runs and the build tool
//! window for builds.

use std::cell::RefCell;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use rover_base::bundle::RsBundle;
use rover_base::cancel::CancellationToken;
use rover_base::experiments::RsExperiments;
use rover_base::ids::FileId;
use rover_base::notifications::{NotificationSink, RecordingNotificationSink};
use rover_base::openapiext::{
    CommandLineExt, ProcessListener, ProcessOutputType, is_feature_enabled,
};
use rover_base::text::TextSize;
use rover_base::user_data::UserDataMap;
use rover_cargo::project::model::impl_::TestCargoProjectsServiceImpl;
use rover_cargo::toolchain::impl_::CompilerArtifactMessage;
use rover_cargo::toolchain::tools::{CargoExt, TEST_NOCAPTURE_ENABLED};
use rover_cargo::toolchain::{CargoCommandLine, EnvironmentVariablesData};
use rover_cargo::util::CargoArgsParser;
use rover_cargo::util::ansi::AnsiEscapeDecoder;
use rover_core::psi::element::{PsiElement as _, PsiNode, RsNode};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_db::index::GlobalSearchScope;
use rover_ide::actions::RsBuildAction;
use rover_ide::framework::find_element_at;
use rover_ide::runconfig::CargoTestRunState;
use rover_ide::runconfig::buildtool::{
    BuildEnvironment, BuildEvent, BuildEventId, BuildOutputInstantReader, BuildOutputParser,
    BuildProgress, CargoBuildContext, CargoBuildResult, EventResult, RsBuildEventsConverter,
};
use rover_ide::runconfig::command::{
    CargoCommandConfiguration, CargoExecutableRunConfigurationProducer,
    CargoRunConfigurationProducer, CleanConfiguration, CompositeCargoRunConfigurationProducer,
    ConfigurationContext, ContextElement, Location, ParsedCommand,
};
use rover_ide::runconfig::target::UtilsCargoCommandConfigurationExt;
use rover_ide::runconfig::test::{
    CargoBenchRunConfigurationProducer, CargoTestEventsConverter, CargoTestLocator,
    CargoTestRunConfigurationProducer, ServiceMessageBuilder, ServiceMessageVisitor,
};
use rover_ide::runconfig::utils::{
    add_format_json_option, build_project, create_cargo_command_run_configuration,
    has_cargo_project,
};
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_test_harness::hooks::{
    BuildViewEvent, ExecutionEvent, ExecutionOutcome, HookError, HookResult, ProcessTextKind,
    RunConfigurationContext, RunConfigurationProducerKind,
};

const TEST_FRAMEWORK_NAME: &str = "Cargo Test";

/// Makes Cargo build a test project in its own `target` directory rather than in the one the
/// test binary itself may have been built with.
fn isolate_target_directory(command: &mut Command) {
    command.env_remove("CARGO_TARGET_DIR");
}

/// `RunConfigurationProducer.createConfigurationFromContext` for a caret or a location.
pub fn run_configuration_from_context(
    db: &RoverDb,
    context: RunConfigurationContext<'_>,
    producer: RunConfigurationProducerKind,
) -> HookResult<Option<CargoCommandConfiguration>> {
    let context = configuration_context(db, context)?;
    Ok(with_producer(producer, |producer| {
        producer.create_configuration_from_context(&context)
    })
    .map(|it| it.configuration))
}

/// `RunConfigurationProducer.isConfigurationFromContext` for a caret or a location.
pub fn is_configuration_from_context(
    db: &RoverDb,
    configuration: &CargoCommandConfiguration,
    context: RunConfigurationContext<'_>,
    producer: RunConfigurationProducerKind,
) -> HookResult<bool> {
    let context = configuration_context(db, context)?;
    Ok(with_producer(producer, |producer| {
        producer.is_configuration_from_context(configuration, &context)
    }))
}

fn with_producer<R>(
    producer: RunConfigurationProducerKind,
    f: impl FnOnce(&dyn CargoRunConfigurationProducer) -> R,
) -> R {
    match producer {
        RunConfigurationProducerKind::Executable => {
            f(&CargoExecutableRunConfigurationProducer::new())
        }
        RunConfigurationProducerKind::Test => f(&CargoTestRunConfigurationProducer::new()),
        RunConfigurationProducerKind::Bench => f(&CargoBenchRunConfigurationProducer::new()),
        RunConfigurationProducerKind::Composite => {
            f(&CompositeCargoRunConfigurationProducer::new())
        }
    }
}

/// The configuration context of the element at the caret, or of a file or directory.
fn configuration_context<'db>(
    db: &'db RoverDb,
    context: RunConfigurationContext<'_>,
) -> HookResult<ConfigurationContext<'db>> {
    let element = match context {
        RunConfigurationContext::Caret(editor) => {
            let root = db
                .rust_syntax(editor.file_id())
                .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
            let token = find_element_at(&root, editor.caret_offset())
                .ok_or_else(|| HookError::Failed("no element at the caret".to_owned()))?;
            let node = token
                .parent()
                .ok_or_else(|| HookError::Failed("a token without parent".to_owned()))?;
            ContextElement::Node(PsiNode::new(RsNode::from(node)))
        }
        RunConfigurationContext::Location(file) if db.vfs().is_directory(file) => {
            ContextElement::Directory(file)
        }
        RunConfigurationContext::Location(file) => {
            let file = RsFile::from_file_id(db, file)
                .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
            ContextElement::Node(file.psi())
        }
    };
    Ok(ConfigurationContext::new(
        db,
        Location::from_psi_element(db, element),
        None,
        Vec::new(),
    ))
}

/// The Cargo projects of a test fixture as the context of Cargo command lines.
fn cargo_projects(db: &RoverDb) -> HookResult<Arc<TestCargoProjectsServiceImpl>> {
    db.try_service::<TestCargoProjectsServiceImpl>()
        .ok_or_else(|| HookError::Failed("no Cargo projects service".to_owned()))
}

/// `CargoCommandConfiguration.showTestToolWindow`: test commands run in the test console
/// unless their output must not be captured.
fn show_test_tool_window(
    configuration: &CargoCommandConfiguration,
    command_line: &CargoCommandLine,
) -> bool {
    CargoTestRunState::is_test_tool_window_enabled()
        && matches!(command_line.command.as_str(), "test" | "bench")
        && !command_line
            .additional_arguments
            .iter()
            .any(|it| it == "--nocapture")
        && !TEST_NOCAPTURE_ENABLED.load(Ordering::Relaxed)
        && !configuration.has_remote_target()
}

/// Runs `configuration` with the default executor: `CargoTestRunState` in the test console
/// for tests, `CargoRunState` otherwise.
pub fn execute_run_configuration(
    db: &RoverDb,
    configuration: &CargoCommandConfiguration,
) -> HookResult<ExecutionOutcome> {
    let clean = match configuration.clean(db) {
        CleanConfiguration::Ok(it) => it,
        CleanConfiguration::Err(error) => {
            return Ok(ExecutionOutcome::NotStarted {
                cause: Some(error.message),
            });
        }
    };
    let context = cargo_projects(db)?;
    let test_console = show_test_tool_window(configuration, &clean.cmd);
    let stdin = match &clean.cmd.redirect_input_from {
        Some(path) => match std::fs::read(path) {
            Ok(input) => Some(input),
            Err(error) => {
                return Ok(ExecutionOutcome::NotStarted {
                    cause: Some(format!("cannot read {path}: {error}")),
                });
            }
        },
        None => None,
    };
    let (mut command, converter) = if test_console {
        let state = CargoTestRunState::new(
            db,
            Arc::new(RecordingNotificationSink::default()),
            &UserDataMap::new(),
            configuration.clone(),
            clean.cmd.clone(),
            clean.toolchain.clone(),
        );
        let rustc_version = state.rust_version().map(|it| it.semver);
        let converter = CargoTestEventsConverter::new(TEST_FRAMEWORK_NAME, rustc_version);
        (state.to_command(&**context), Some(converter))
    } else {
        let working_directory = CargoCommandConfiguration::find_cargo_project_list(
            db,
            &clean.cmd.additional_arguments,
            Some(&clean.cmd.working_directory),
        )
        .map(|it| it.working_directory().to_owned());
        let command = clean
            .toolchain
            .cargo_or_wrapper(working_directory.as_deref())
            .to_colored_command_line(&**context, &clean.cmd);
        (command, None)
    };
    isolate_target_directory(&mut command);
    let console = TestConsole {
        db,
        state: RefCell::new(ConsoleState {
            converter,
            decoder: AnsiEscapeDecoder::default(),
            events: vec![ExecutionEvent::Text {
                text: format!("{}\n", command.command_line_string()),
                kind: ProcessTextKind::System,
            }],
            exit_code: -1,
        }),
    };
    let result = command.execute(
        &CancellationToken::never(),
        stdin.as_deref(),
        None,
        Some(&console),
    );
    if let Err(error) = &result
        && error.output().is_none()
    {
        return Ok(ExecutionOutcome::NotStarted {
            cause: Some(error.to_string()),
        });
    }
    let state = console.state.into_inner();
    Ok(ExecutionOutcome::Terminated {
        test_console,
        events: state.events,
        exit_code: state.exit_code,
    })
}

struct ConsoleState {
    converter: Option<CargoTestEventsConverter>,
    decoder: AnsiEscapeDecoder,
    events: Vec<ExecutionEvent>,
    exit_code: i32,
}

/// The console of a run: test runs go through the test events converter,
/// `OutputToGeneralTestEventsConverter`; the exit code is shown at the end,
/// `ProcessTerminatedListener`.
struct TestConsole<'db> {
    db: &'db RoverDb,
    state: RefCell<ConsoleState>,
}

#[derive(Default)]
struct CollectingVisitor {
    events: Vec<ExecutionEvent>,
}

impl ServiceMessageVisitor for CollectingVisitor {
    fn on_tests_reporter_attached(&mut self) {
        self.events.push(ExecutionEvent::TestsReporterAttached);
    }

    fn visit_service_message(
        &mut self,
        message: &ServiceMessageBuilder,
        _output_type: ProcessOutputType,
    ) {
        self.events.push(ExecutionEvent::TestEvent(message.clone()));
    }
}

impl ProcessListener for TestConsole<'_> {
    /// The process handler decodes the colors of the output, so the console receives the
    /// text in chunks of the same color, `KillableColoredProcessHandler`.
    fn on_text_available(&self, text: &str, output_type: ProcessOutputType) {
        let kind = match output_type {
            ProcessOutputType::Stdout => ProcessTextKind::Stdout,
            ProcessOutputType::Stderr => ProcessTextKind::Stderr,
        };
        let state = &mut *self.state.borrow_mut();
        let ConsoleState {
            converter,
            decoder,
            events,
            ..
        } = state;
        decoder.escape_text(text, output_type, &mut |chunk, _| {
            let mut visitor = CollectingVisitor::default();
            let converted = converter.as_mut().is_some_and(|converter| {
                converter.process_service_messages(self.db, chunk, output_type, &mut visitor)
            });
            let text = chunk.to_owned();
            events.push(if converted {
                ExecutionEvent::ConvertedText { text, kind }
            } else {
                ExecutionEvent::Text { text, kind }
            });
            events.append(&mut visitor.events);
        });
    }

    fn process_terminated(&self, exit_code: i32) {
        let mut state = self.state.borrow_mut();
        state.exit_code = exit_code;
        state.events.push(ExecutionEvent::Text {
            text: format!("\nProcess finished with exit code {exit_code}\n"),
            kind: ProcessTextKind::System,
        });
    }
}

/// Where the test with the location URL `url` navigates to: the line of a doctest, or the
/// name of the test element, `CargoTestLocator`.
pub fn test_location(db: &RoverDb, url: &str) -> HookResult<Option<(FileId, TextSize)>> {
    let Some((protocol, path)) = url.split_once("://") else {
        return Ok(None);
    };
    let Some(location) =
        CargoTestLocator::get_location(db, protocol, path, &GlobalSearchScope::All)
            .into_iter()
            .next()
    else {
        return Ok(None);
    };
    let Some(file) = location.element.file_id() else {
        return Ok(None);
    };
    let offset = match location.line {
        Some(line) => {
            let text = db
                .file_text(file)
                .ok_or_else(|| HookError::Failed("the test file has no text".to_owned()))?;
            let start: usize = text
                .split_inclusive('\n')
                .take(line as usize)
                .map(str::len)
                .sum();
            TextSize::new(start as u32)
        }
        None => {
            let syntax = location.element.syntax(db);
            support::token(&syntax, SyntaxKind::IDENTIFIER.raw())
                .map_or_else(|| syntax.text_range().start(), |it| it.text_range().start())
        }
    };
    Ok(Some((file, offset)))
}

/// The user data of the project the builds share, e.g. the build semaphore.
#[derive(Default)]
struct ProjectBuildData(UserDataMap);

/// The execution environment of a build started directly, outside of a run.
struct DirectBuildEnvironment;

impl BuildEnvironment for DirectBuildEnvironment {
    fn set_artifacts(&self, _artifacts: Option<Vec<CompilerArtifactMessage>>) {}

    fn notify_process_not_started(&self) {}
}

/// `CargoBuildManager.cargoBuildPatch`: JSON messages with rendered diagnostics, and progress
/// shown although the output is not a terminal.
fn cargo_build_patch(command_line: CargoCommandLine) -> CargoCommandLine {
    let mut additional_arguments = command_line.additional_arguments.clone();
    for quiet in ["-q", "--quiet"] {
        if let Some(index) = additional_arguments.iter().position(|it| it == quiet) {
            additional_arguments.remove(index);
        }
    }
    add_format_json_option(
        &mut additional_arguments,
        "--message-format",
        "json-diagnostic-rendered-ansi",
    );
    let old_variables = &command_line.environment_variables;
    let mut envs = old_variables.envs.clone();
    envs.insert("CARGO_TERM_PROGRESS_WHEN".to_owned(), "always".to_owned());
    envs.insert("CARGO_TERM_PROGRESS_WIDTH".to_owned(), "1000".to_owned());
    let environment_variables =
        EnvironmentVariablesData::create(envs, old_variables.is_pass_parent_envs);
    CargoCommandLine {
        additional_arguments,
        environment_variables,
        ..command_line
    }
}

/// `CargoBuildManager.build` with the output of the process handled by `CargoBuildAdapter`.
pub fn build(
    db: &RoverDb,
    configuration: &CargoCommandConfiguration,
    indicator: Arc<dyn BuildProgress>,
    listener: &mut dyn FnMut(BuildViewEvent),
) -> HookResult<CargoBuildResult> {
    build_recording_command_line(db, configuration, indicator, listener, &mut None)
}

/// [`build`], storing the command line of the build in `last_build_command_line` once the
/// build is about to start, `CargoBuildManager.lastBuildCommandLine`.
fn build_recording_command_line(
    db: &RoverDb,
    configuration: &CargoCommandConfiguration,
    indicator: Arc<dyn BuildProgress>,
    listener: &mut dyn FnMut(BuildViewEvent),
    last_build_command_line: &mut Option<CargoCommandLine>,
) -> HookResult<CargoBuildResult> {
    let canceled = CargoBuildResult::new(false, true, 0, 0, 0, 0, String::new());
    let CleanConfiguration::Ok(clean) = configuration.clean(db) else {
        return Ok(canceled);
    };
    let Some(cargo_project) = CargoCommandConfiguration::find_cargo_project_list(
        db,
        &clean.cmd.additional_arguments,
        Some(&clean.cmd.working_directory),
    ) else {
        return Ok(canceled);
    };
    let context_projects = cargo_projects(db)?;
    let command_line = cargo_build_patch(clean.cmd.clone());
    *last_build_command_line = Some(command_line.clone());
    let project_data = db.service_or_register(|| Arc::new(ProjectBuildData::default()));
    let notifications: Arc<dyn NotificationSink> = Arc::new(RecordingNotificationSink::default());
    let task_name = RsBundle::message("progress.title.build", &[]);
    let build_id = BuildEventId::new_object();
    let context = CargoBuildContext::new(
        cargo_project.clone(),
        &project_data.0,
        Arc::new(DirectBuildEnvironment),
        notifications,
        task_name.clone(),
        RsBundle::message("progress.text.building1", &[]),
        matches!(command_line.command.as_str(), "test" | "bench"),
        build_id.clone(),
        build_id.clone(),
    );

    *context.base.indicator.lock() = Some(indicator.clone());
    indicator.set_text(&context.progress_title);
    indicator.set_text2("");
    if !context.wait_and_start() {
        return context
            .result
            .get()
            .map_err(|error| HookError::Failed(format!("the build failed: {error:?}")));
    }

    listener(BuildViewEvent::StartBuild {
        id: build_id.clone(),
        message: RsBundle::message("build.event.message.running", &[&task_name]),
        build_title: RsBundle::message("build.event.title.run.cargo.command", &[]),
    });
    let mut command = clean
        .toolchain
        .cargo_or_wrapper(Some(cargo_project.working_directory()))
        .to_colored_command_line(&**context_projects, &command_line);
    isolate_target_directory(&mut command);
    let adapter = CargoBuildAdapter {
        state: RefCell::new(BuildAdapterState {
            converter: RsBuildEventsConverter::new(context.base.clone()),
            reader: LineReader {
                build_id: build_id.clone(),
                pending: String::new(),
            },
            listener,
            exit_code: -1,
        }),
    };
    let result = command.execute(&indicator.cancellation_token(), None, None, Some(&adapter));
    let mut state = adapter.state.into_inner();
    state.flush();
    let exit_code = match &result {
        Err(error) if error.output().is_none() => -1,
        _ => state.exit_code,
    };

    let is_success = exit_code == 0 && context.base.errors.load(Ordering::SeqCst) == 0;
    let is_canceled = indicator.is_canceled();
    let (status, result) = if is_canceled {
        ("canceled", EventResult::Skipped)
    } else if is_success {
        (
            "successful",
            EventResult::Success {
                is_up_to_date: false,
            },
        )
    } else {
        ("failed", EventResult::Failure)
    };
    (state.listener)(BuildViewEvent::FinishBuild {
        id: build_id,
        message: RsBundle::message("build.event.message.", &[&task_name, &status]),
        result,
    });
    context.finished(is_success);
    context
        .result
        .get()
        .map_err(|error| HookError::Failed(format!("the build failed: {error:?}")))
}

const BUILDABLE_COMMANDS: [&str; 3] = ["run", "test", "bench"];

/// `RsBuildAction.performForContext`: `ProjectTaskManager.buildAllModules` run by
/// `CargoBuildTaskRunner` with the build tool window, `Project.buildProject` without it.
pub fn perform_build_action(
    db: &RoverDb,
    selected_configuration: Option<&CargoCommandConfiguration>,
    indicator: Arc<dyn BuildProgress>,
    listener: &mut dyn FnMut(BuildViewEvent),
) -> HookResult<Option<CargoCommandLine>> {
    let mut last_build_command_line = None;
    if !is_feature_enabled(RsExperiments::BUILD_TOOL_WINDOW)
        || selected_configuration.is_some_and(CargoCommandConfiguration::has_remote_target)
    {
        RsBuildAction.perform_for_context(db);
        return Ok(last_build_command_line);
    }
    if !can_run_module_build_task(db, selected_configuration) {
        return Ok(last_build_command_line);
    }
    for configuration in expand_module_build_task(db, selected_configuration) {
        let result = build_recording_command_line(
            db,
            &configuration,
            indicator.clone(),
            listener,
            &mut last_build_command_line,
        )?;
        if result.canceled || !result.succeeded {
            break;
        }
    }
    Ok(last_build_command_line)
}

/// `CargoBuildTaskRunner.canRun` for the `ModuleBuildTask` of the project.
fn can_run_module_build_task(
    db: &RoverDb,
    selected_configuration: Option<&CargoCommandConfiguration>,
) -> bool {
    has_cargo_project(db) || selected_configuration.is_some_and(is_build_tool_window_available)
}

/// `CargoBuildManager.isBuildToolWindowAvailable` of a configuration building before it runs.
fn is_build_tool_window_available(configuration: &CargoCommandConfiguration) -> bool {
    is_feature_enabled(RsExperiments::BUILD_TOOL_WINDOW)
        && (!configuration.has_remote_target() || configuration.build_target.is_local())
}

/// `CargoBuildTaskRunner.expandTask`: the build configuration of the selected configuration,
/// or `cargo build --all` for every Cargo project.
fn expand_module_build_task(
    db: &RoverDb,
    selected_configuration: Option<&CargoCommandConfiguration>,
) -> Vec<CargoCommandConfiguration> {
    if let Some(selected_configuration) = selected_configuration {
        return get_build_configuration(selected_configuration)
            .into_iter()
            .collect();
    }
    build_project(db)
        .into_iter()
        .map(|(_, command_line)| {
            let mut configuration = create_cargo_command_run_configuration(db, &command_line, None);
            configuration.emulate_terminal = false;
            configuration
        })
        .collect()
}

/// `CargoBuildManager.isBuildConfiguration`.
fn is_build_configuration(configuration: &CargoCommandConfiguration) -> bool {
    let Some(parsed) = ParsedCommand::parse(&configuration.command) else {
        return false;
    };
    match parsed.command.as_str() {
        "build" | "check" | "clippy" => true,
        "test" | "bench" => {
            CargoArgsParser::parse_args(&parsed.command, &parsed.additional_arguments)
                .command_arguments
                .iter()
                .any(|it| it == "--no-run")
        }
        _ => false,
    }
}

/// `CargoBuildManager.getBuildConfiguration`: the configuration building what `configuration`
/// runs.
fn get_build_configuration(
    configuration: &CargoCommandConfiguration,
) -> Option<CargoCommandConfiguration> {
    if is_build_configuration(configuration) {
        return Some(configuration.clone());
    }
    let parsed = ParsedCommand::parse(&configuration.command)?;
    if !BUILDABLE_COMMANDS.contains(&parsed.command.as_str()) {
        return None;
    }
    let mut command_arguments =
        CargoArgsParser::parse_args(&parsed.command, &parsed.additional_arguments)
            .command_arguments;
    command_arguments.extend(configuration.local_build_args_for_remote_run(&[]));

    // https://github.com/intellij-rust/intellij-rust/issues/3707
    if parsed.command == "test" && command_arguments.iter().any(|it| it == "--doc") {
        return None;
    }

    let build_command: &[&str] = match parsed.command.as_str() {
        "run" => &["build"],
        "test" => &["test", "--no-run"],
        "bench" => &["bench", "--no-run"],
        _ => return None,
    };
    let toolchain = parsed.toolchain.map(|it| format!("+{it}"));
    let mut build_configuration = configuration.clone();
    build_configuration.name = format!("Build `{}`", build_configuration.name);
    build_configuration.command = toolchain
        .iter()
        .map(String::as_str)
        .chain(build_command.iter().copied())
        .chain(command_arguments.iter().map(String::as_str))
        .map(escape_parameter)
        .collect::<Vec<_>>()
        .join(" ");
    build_configuration.emulate_terminal = false;
    // Building requires neither root privileges nor input.
    build_configuration.with_sudo = false;
    build_configuration.set_redirect_input(false);
    if !build_configuration.build_target.is_remote() {
        build_configuration.set_default_target_name(None);
    }
    Some(build_configuration)
}

/// `ParametersListUtil.escape`: quotes an argument so that `ParametersListUtil.parse` reads it
/// back.
fn escape_parameter(argument: &str) -> String {
    let mut escaped = argument.replace('"', "\\\"");
    if escaped.is_empty() || escaped.contains(char::is_whitespace) || escaped.contains('|') {
        let trailing_backslashes = escaped.len() - escaped.trim_end_matches('\\').len();
        escaped = format!("\"{escaped}\"");
        escaped.push_str(&"\\".repeat(trailing_backslashes));
    }
    escaped
}

/// Splits the output of a build into lines; progress messages end with `\r` instead of `\n`
/// and are separate lines too, `BuildOutputInstantReaderImpl`.
struct LineReader {
    build_id: BuildEventId,
    pending: String,
}

impl BuildOutputInstantReader for LineReader {
    fn build_id(&self) -> BuildEventId {
        self.build_id.clone()
    }

    fn parent_event_id(&self) -> BuildEventId {
        self.build_id.clone()
    }

    fn read_line(&mut self) -> Option<String> {
        None
    }

    fn push_back(&mut self, _num_lines: usize) {}
}

struct BuildAdapterState<'a> {
    converter: RsBuildEventsConverter,
    reader: LineReader,
    listener: &'a mut dyn FnMut(BuildViewEvent),
    exit_code: i32,
}

impl BuildAdapterState<'_> {
    fn append(&mut self, text: &str) {
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        self.reader.pending.push_str(&text);
        while let Some(end) = self.reader.pending.find('\n') {
            let line: String = self.reader.pending.drain(..=end).collect();
            self.parse_line(line.trim_end_matches('\n'));
        }
    }

    fn flush(&mut self) {
        let line = std::mem::take(&mut self.reader.pending);
        if !line.is_empty() {
            self.parse_line(&line);
        }
        let listener = &mut *self.listener;
        self.converter
            .finish(&mut |event| listener(BuildViewEvent::Event(event)));
    }

    fn parse_line(&mut self, line: &str) {
        let listener = &mut *self.listener;
        let mut forward = |event: BuildEvent| listener(BuildViewEvent::Event(event));
        self.converter.parse(line, &mut self.reader, &mut forward);
    }
}

/// `CargoBuildAdapter`: feeds the build output to the build events converter.
struct CargoBuildAdapter<'a> {
    state: RefCell<BuildAdapterState<'a>>,
}

impl ProcessListener for CargoBuildAdapter<'_> {
    fn on_text_available(&self, text: &str, _output_type: ProcessOutputType) {
        self.state.borrow_mut().append(text);
    }

    fn process_terminated(&self, exit_code: i32) {
        self.state.borrow_mut().exit_code = exit_code;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_patch_requests_json_messages_and_progress() {
        let command_line = CargoCommandLine::with_arguments(
            "build",
            camino::Utf8PathBuf::from("/project"),
            vec!["-q".to_owned(), "--release".to_owned()],
        );
        let patched = cargo_build_patch(command_line);
        assert_eq!(
            patched.additional_arguments,
            [
                "--message-format=json-diagnostic-rendered-ansi",
                "--release"
            ]
        );
        assert_eq!(
            patched
                .environment_variables
                .envs
                .get("CARGO_TERM_PROGRESS_WHEN")
                .map(String::as_str),
            Some("always")
        );
    }
}
