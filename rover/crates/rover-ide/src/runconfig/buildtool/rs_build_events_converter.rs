//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/buildtool/RsBuildEventsConverter.kt

use std::sync::atomic::Ordering;
use std::sync::{Arc, LazyLock};

use camino::{Utf8Path, Utf8PathBuf};
use regex::Regex;
use rover_base::bundle::RsBundle;
use rover_base::openapiext::JsonUtils;
use rover_base::stdext::UtilsStrExt;
use rover_cargo::toolchain::impl_::{
    CargoMetadataCrateType, CargoMetadataTargetKind, CargoTopMessage, CompilerArtifactMessage,
    RustcMessage,
};
use rover_cargo::util::ansi::{AnsiEscapeDecoder, AnsiEscapeDecoderExt, RsAnsiEscapeDecoder};
use rustc_hash::FxHashSet;
use serde_json::Value;

use super::cargo_build_context::{BuildEventId, CargoBuildContextBase, current_time_millis};

static PROGRESS_TOTAL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)/(\d+)").expect("invalid regex"));

/// The summary cargo prints after the diagnostics of a unit, e.g. ``"`foo` (lib) generated 2
/// warnings"``.
static GENERATED_SUMMARY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^`[^`]+` \(.+\) generated \d+ (warning|error)").expect("invalid regex")
});

const MESSAGES_TO_IGNORE: &[&str] = &[
    "Build failed, waiting for other jobs to finish",
    "Build failed",
];

const ERROR_OR_WARNING: &[MessageEventKind] = &[MessageEventKind::Error, MessageEventKind::Warning];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MessageEventKind {
    Error,
    Warning,
    Info,
    Statistics,
    Simple,
}

/// A zero-based range in a file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FilePosition {
    pub file: Utf8PathBuf,
    pub start_line: i32,
    pub start_column: i32,
    pub end_line: i32,
    pub end_column: i32,
}

impl FilePosition {
    pub fn new(
        file: Utf8PathBuf,
        start_line: i32,
        start_column: i32,
        end_line: i32,
        end_column: i32,
    ) -> FilePosition {
        FilePosition {
            file,
            start_line,
            start_column,
            end_line,
            end_column,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StartEvent {
    pub id: BuildEventId,
    pub parent_id: Option<BuildEventId>,
    /// Milliseconds since the Unix epoch.
    pub event_time: i64,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum EventResult {
    Success { is_up_to_date: bool },
    Failure,
    Skipped,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FinishEvent {
    pub id: BuildEventId,
    pub parent_id: Option<BuildEventId>,
    /// Milliseconds since the Unix epoch.
    pub event_time: i64,
    pub message: String,
    pub result: EventResult,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct OutputBuildEvent {
    pub parent_id: Option<BuildEventId>,
    pub message: String,
    pub is_stdout: bool,
}

/// A message located in a file, the equivalent of IntelliJ's `FileMessageEventImpl`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MessageEvent {
    pub parent_id: Option<BuildEventId>,
    pub kind: MessageEventKind,
    pub group: String,
    pub message: String,
    pub detailed_message: Option<String>,
    pub file_position: FilePosition,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum BuildEvent {
    Start(StartEvent),
    Finish(FinishEvent),
    Output(OutputBuildEvent),
    Message(MessageEvent),
}

/// Reads the lines of the build output following the line being parsed.
pub trait BuildOutputInstantReader {
    fn build_id(&self) -> BuildEventId;

    fn parent_event_id(&self) -> BuildEventId;

    fn read_line(&mut self) -> Option<String>;

    fn push_back(&mut self, num_lines: usize);
}

pub trait BuildOutputParser {
    /// Returns `true` if the line is consumed by the parser and shouldn't be reported as is.
    fn parse(
        &mut self,
        line: &str,
        reader: &mut dyn BuildOutputInstantReader,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) -> bool;
}

pub struct RsBuildEventsConverter {
    context: Arc<CargoBuildContextBase>,
    decoder: AnsiEscapeDecoder,
    start_events: Vec<StartEvent>,
    message_events: FxHashSet<MessageEvent>,
    json_buffer: String,
    is_under_dark_theme: bool,
    pending_warning: Option<PendingWarning>,
}

/// A warning of cargo itself, kept until the next line shows whether it is located in a
/// manifest.
struct PendingWarning {
    message: String,
    detailed_message: String,
}

impl RsBuildEventsConverter {
    pub fn new(context: Arc<CargoBuildContextBase>) -> RsBuildEventsConverter {
        RsBuildEventsConverter {
            context,
            decoder: AnsiEscapeDecoder::default(),
            start_events: Vec::new(),
            message_events: FxHashSet::default(),
            json_buffer: String::new(),
            is_under_dark_theme: false,
            pending_warning: None,
        }
    }

    /// Whether 8-bit and 24-bit ANSI colors are quantized for a dark color scheme.
    pub fn set_under_dark_theme(&mut self, is_under_dark_theme: bool) {
        self.is_under_dark_theme = is_under_dark_theme;
    }

    fn try_handle_rustc_message(
        &mut self,
        json_object: &Value,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) -> bool {
        let Some(top_message) = CargoTopMessage::from_json(json_object) else {
            return false;
        };
        let rustc_message = &top_message.message;

        let detailed_message = rustc_message
            .rendered
            .as_deref()
            .map(|it| RsAnsiEscapeDecoder::quantize_ansi_colors(it, self.is_under_dark_theme));
        if let Some(detailed_message) = &detailed_message {
            accept_text(
                message_consumer,
                Some(&self.context.parent_id),
                &with_new_line(detailed_message),
            );
        }

        let message = rustc_message
            .message
            .trim()
            .capitalized()
            .trim_end_matches('.')
            .to_owned();
        if message.starts_with("Aborting due") || message.ends_with("emitted") {
            return true;
        }

        let parent_event_id = BuildEventId::Text(package_name_and_version(&top_message.package_id));

        let kind = get_message_kind(&rustc_message.level);
        if kind == MessageEventKind::Simple {
            return true;
        }

        let file_position = self.get_file_position(rustc_message);
        let message_event = create_message_event(
            &self.context.working_directory(),
            &parent_event_id,
            kind,
            &message,
            detailed_message.as_deref(),
            file_position,
        );
        if self.message_events.insert(message_event.clone()) {
            if self.start_events.iter().all(|it| it.id != parent_event_id) {
                let BuildEventId::Text(parent_event_id) = &parent_event_id else {
                    unreachable!("the parent event id is a text");
                };
                let compiling =
                    RsBundle::message("build.event.message.compiling.0", &[parent_event_id]);
                self.handle_compiling_message(&compiling, false, message_consumer);
            }

            message_consumer(BuildEvent::Message(message_event));

            if kind == MessageEventKind::Error {
                self.context.errors.fetch_add(1, Ordering::SeqCst);
                if let Some(code) = &rustc_message.code {
                    self.context.error_codes.insert(code.code.clone());
                }
            } else {
                self.context.warnings.fetch_add(1, Ordering::SeqCst);
            }
        }

        true
    }

    fn try_handle_rustc_artifact(&mut self, json_object: &Value) -> bool {
        let Some(rustc_artifact) = CompilerArtifactMessage::from_json(json_object) else {
            return false;
        };

        let is_suitable_target = match rustc_artifact.target.clean_kind() {
            CargoMetadataTargetKind::Bin => true,
            CargoMetadataTargetKind::Example => {
                rustc_artifact.target.clean_crate_types() == [CargoMetadataCrateType::Bin]
            }
            CargoMetadataTargetKind::Test | CargoMetadataTargetKind::Bench => true,
            CargoMetadataTargetKind::Lib => rustc_artifact.profile.test,
            _ => false,
        };
        if !is_suitable_target || self.context.is_test_build && !rustc_artifact.profile.test {
            return true;
        }

        self.context.artifacts.lock().push(rustc_artifact);

        true
    }

    fn try_handle_cargo_message(
        &mut self,
        line: &str,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) -> bool {
        let clean_line = self.decoder.remove_escape_sequences(line);
        if clean_line.is_empty() {
            return true;
        }

        let kind = get_message_kind(clean_line.split(':').next().unwrap_or(&clean_line));
        let message = if ERROR_OR_WARNING.contains(&kind) {
            clean_line
                .split_once(':')
                .map_or(clean_line.as_str(), |it| it.1)
        } else {
            clean_line.as_str()
        };
        let is_manifest_warning = kind == MessageEventKind::Warning
            && is_manifest_path(message.split(": ").next().unwrap_or("").trim());
        let internal_compiler_error =
            RsBundle::message("build.event.message.internal.compiler.error", &[]);
        let message = message
            .strip_prefix(internal_compiler_error.as_str())
            .unwrap_or(message)
            .trim()
            .capitalized()
            .trim_end_matches('.')
            .to_owned();

        if message.starts_with("Compiling") || message.starts_with("Checking") {
            self.handle_compiling_message(&message, false, message_consumer);
        } else if message.starts_with("Fresh") {
            self.handle_compiling_message(&message, true, message_consumer);
        } else if message.starts_with("Building") {
            self.handle_progress_message(&clean_line, message_consumer);
            return true;
        } else if message.starts_with("Downloading")
            || message.starts_with("Checkout")
            || message.starts_with("Fetch")
        {
            return true;
        } else if message.starts_with("Finished") {
            self.handle_finished_message(None, message_consumer);
        } else if message.starts_with("Could not compile") {
            let after_backtick = message.split_once('`').map_or(message.as_str(), |it| it.1);
            let task_name = after_backtick.split('`').next().unwrap_or(after_backtick);
            self.handle_finished_message(Some(task_name), message_consumer);
        } else if kind == MessageEventKind::Warning {
            if !is_manifest_warning && !GENERATED_SUMMARY_RE.is_match(&message) {
                self.pending_warning = Some(PendingWarning {
                    message,
                    detailed_message: line.to_owned(),
                });
            }
        } else if kind == MessageEventKind::Error {
            self.handle_problem_message(kind, &message, Some(line), message_consumer);
        }

        accept_text(
            message_consumer,
            Some(&self.context.parent_id),
            &with_new_line(line),
        );
        true
    }

    fn handle_compiling_message(
        &mut self,
        original_message: &str,
        is_up_to_date: bool,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) {
        let replaced = original_message.replace(
            &RsBundle::message("build.event.message.fresh", &[]),
            &RsBundle::message("build.event.message.compiling", &[]),
        );
        let message = replaced
            .split('(')
            .next()
            .unwrap_or(&replaced)
            .trim_end()
            .to_owned();
        let event_id = BuildEventId::Text(
            message
                .split_once(' ')
                .map_or(message.as_str(), |it| it.1)
                .replace(" v", " "),
        );
        let start_event = StartEvent {
            id: event_id.clone(),
            parent_id: Some(self.context.parent_id.clone()),
            event_time: current_time_millis(),
            message: message.clone(),
        };
        message_consumer(BuildEvent::Start(start_event.clone()));
        if is_up_to_date {
            message_consumer(BuildEvent::Finish(FinishEvent {
                id: event_id,
                parent_id: Some(self.context.parent_id.clone()),
                event_time: current_time_millis(),
                message,
                result: EventResult::Success {
                    is_up_to_date: true,
                },
            }));
        } else {
            self.start_events.push(start_event);
        }
    }

    fn handle_progress_message(
        &mut self,
        message: &str,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) {
        let after_colon = message.split_once(':').map_or(message, |it| it.1);
        let active_task_names: Vec<&str> = after_colon
            .split(',')
            .map(|it| it.split('(').next().unwrap_or(it).trim())
            .collect();

        let parent_id = &self.context.parent_id;
        self.start_events.retain(|start_event| {
            let is_active = start_event_task_name(start_event)
                .is_some_and(|task_name| active_task_names.contains(&task_name));
            if !is_active {
                message_consumer(BuildEvent::Finish(FinishEvent {
                    id: start_event.id.clone(),
                    parent_id: Some(parent_id.clone()),
                    event_time: current_time_millis(),
                    message: start_event.message.clone(),
                    result: EventResult::Success {
                        is_up_to_date: false,
                    },
                }));
            }
            is_active
        });

        let indicator = self.context.indicator.lock().clone();
        if let Some(indicator) = indicator {
            let progress = parse_progress(message);
            indicator.set_indeterminate(progress.total < 0);
            indicator.set_text(&self.context.progress_title);
            indicator.set_text2(after_colon.trim());
            indicator.set_fraction(progress.fraction);
        }
    }

    fn handle_finished_message(
        &mut self,
        failed_task_name: Option<&str>,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) {
        for start_event in &self.start_events {
            let task_name = start_event_task_name(start_event);
            let result = if failed_task_name == task_name {
                EventResult::Failure
            } else if failed_task_name.is_none() {
                EventResult::Success {
                    is_up_to_date: false,
                }
            } else {
                EventResult::Skipped
            };
            message_consumer(BuildEvent::Finish(FinishEvent {
                id: start_event.id.clone(),
                parent_id: Some(self.context.parent_id.clone()),
                event_time: current_time_millis(),
                message: start_event.message.clone(),
                result,
            }));
        }
    }

    fn handle_problem_message(
        &mut self,
        kind: MessageEventKind,
        message: &str,
        detailed_message: Option<&str>,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) {
        if MESSAGES_TO_IGNORE.contains(&message) {
            return;
        }
        let message_event = create_message_event(
            &self.context.working_directory(),
            &self.context.parent_id,
            kind,
            message,
            detailed_message,
            None,
        );
        if self.message_events.insert(message_event.clone()) {
            message_consumer(BuildEvent::Message(message_event));
            if kind == MessageEventKind::Error {
                self.context.errors.fetch_add(1, Ordering::SeqCst);
            } else {
                self.context.warnings.fetch_add(1, Ordering::SeqCst);
            }
        }
    }

    /// Reports the warning of the previous line unless `line` locates it in a manifest: the
    /// warnings of manifests are not problems of the compiled packages.
    fn handle_pending_warning(&mut self, line: &str, message_consumer: &mut dyn FnMut(BuildEvent)) {
        let Some(warning) = self.pending_warning.take() else {
            return;
        };
        let clean_line = AnsiEscapeDecoder::default().remove_escape_sequences(line);
        let is_in_manifest = clean_line
            .trim_start()
            .strip_prefix("--> ")
            .is_some_and(|location| is_manifest_path(strip_line_and_column(location)));
        if !is_in_manifest {
            self.handle_problem_message(
                MessageEventKind::Warning,
                &warning.message,
                Some(&warning.detailed_message),
                message_consumer,
            );
        }
    }

    /// Reports the warning still kept at the end of the build output.
    pub fn finish(&mut self, message_consumer: &mut dyn FnMut(BuildEvent)) {
        self.handle_pending_warning("", message_consumer);
    }

    fn get_file_position(&self, message: &RustcMessage) -> Option<FilePosition> {
        let span = message.main_span()?;
        let file_path = Utf8Path::new(&span.file_name);
        let file_path = if file_path.is_absolute() {
            file_path.to_owned()
        } else {
            self.context.working_directory().join(file_path)
        };
        Some(FilePosition::new(
            file_path,
            span.line_start as i32 - 1,
            span.column_start as i32 - 1,
            span.line_end as i32 - 1,
            span.column_end as i32 - 1,
        ))
    }
}

impl BuildOutputParser for RsBuildEventsConverter {
    fn parse(
        &mut self,
        line: &str,
        _reader: &mut dyn BuildOutputInstantReader,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) -> bool {
        self.handle_pending_warning(line, message_consumer);

        // If it's not a part of JSON message, process it as a cargo message
        if self.json_buffer.is_empty() && !line.contains("{\"reason\"") {
            let line = RsAnsiEscapeDecoder::quantize_ansi_colors(line, self.is_under_dark_theme);
            return self.try_handle_cargo_message(&line, message_consumer);
        }

        // Add the current line to the JSON buffer and try to parse it as a JSON object
        // If successful, then process the object as a rustc message / artifact
        self.json_buffer.push_str(&with_new_line(line));
        let message = self.json_buffer.trim_start_matches(|it| it != '{');
        let Some(json_object) = JsonUtils::try_parse_json_object(Some(message), true) else {
            return false;
        };
        self.json_buffer.clear();

        let json_object = Value::Object(json_object);
        self.try_handle_rustc_message(&json_object, message_consumer)
            || self.try_handle_rustc_artifact(&json_object)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Progress {
    current: i64,
    total: i64,
    fraction: f64,
}

impl Progress {
    fn new(current: i64, total: i64) -> Progress {
        Progress {
            current,
            total,
            fraction: current as f64 / total as f64,
        }
    }
}

fn parse_progress(message: &str) -> Progress {
    let captures = PROGRESS_TOTAL_RE.captures(message);
    let group = |index: usize| {
        captures
            .as_ref()
            .and_then(|it| it[index].parse::<i64>().ok())
            .unwrap_or(-1)
    };
    Progress::new(group(1), group(2))
}

fn start_event_task_name(start_event: &StartEvent) -> Option<&str> {
    let BuildEventId::Text(id) = &start_event.id else {
        return None;
    };
    let id = id.split_once(' ').map_or(id.as_str(), |it| it.0);
    Some(id.split_once('(').map_or(id, |it| it.0).trim_end())
}

/// `"name version"` of a package id, either `name version (source)` or a package id
/// specification `source#name@version` (with the name omitted when it is the last segment of
/// the source path).
fn package_name_and_version(package_id: &str) -> String {
    let spec = (!package_id.contains(' '))
        .then(|| package_id.rsplit_once('#'))
        .flatten();
    let Some((source, fragment)) = spec else {
        return package_id
            .split_once('(')
            .map_or(package_id, |it| it.0)
            .trim_end()
            .to_owned();
    };
    match fragment.split_once('@') {
        Some((name, version)) => format!("{name} {version}"),
        None => {
            let path = source.split_once('?').map_or(source, |it| it.0);
            let name = path
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or(path);
            format!("{name} {fragment}")
        }
    }
}

fn is_manifest_path(path: &str) -> bool {
    Utf8Path::new(path).file_name() == Some("Cargo.toml")
}

/// The path of a `path:line:column` location.
fn strip_line_and_column(location: &str) -> &str {
    let mut path = location.trim();
    for _ in 0..2 {
        match path.rsplit_once(':') {
            Some((prefix, number)) if number.chars().all(|it| it.is_ascii_digit()) => path = prefix,
            _ => break,
        }
    }
    path
}

fn with_new_line(text: &str) -> String {
    if text.ends_with(['\n', '\r']) {
        text.to_owned()
    } else {
        format!("{text}\n")
    }
}

fn accept_text(
    message_consumer: &mut dyn FnMut(BuildEvent),
    parent_id: Option<&BuildEventId>,
    text: &str,
) {
    message_consumer(BuildEvent::Output(OutputBuildEvent {
        parent_id: parent_id.cloned(),
        message: text.to_owned(),
        is_stdout: true,
    }));
}

fn get_message_kind(kind: &str) -> MessageEventKind {
    match kind {
        "error" | "error: internal compiler error" => MessageEventKind::Error,
        "warning" => MessageEventKind::Warning,
        _ => MessageEventKind::Simple,
    }
}

fn create_message_event(
    working_directory: &Utf8Path,
    parent_event_id: &BuildEventId,
    kind: MessageEventKind,
    message: &str,
    detailed_message: Option<&str>,
    file_position: Option<FilePosition>,
) -> MessageEvent {
    MessageEvent {
        parent_id: Some(parent_event_id.clone()),
        kind,
        group: RsBundle::message("rust.compiler", &[]),
        message: message.to_owned(),
        detailed_message: detailed_message.map(str::to_owned),
        file_position: file_position
            .unwrap_or_else(|| FilePosition::new(working_directory.to_owned(), 0, 0, 0, 0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_parsing() {
        let progress = parse_progress("Building [=====>   ] 3/4: foo(build), bar");
        assert_eq!((progress.current, progress.total), (3, 4));
        assert_eq!(progress.fraction, 0.75);
        let progress = parse_progress("Building");
        assert_eq!((progress.current, progress.total), (-1, -1));
    }

    #[test]
    fn package_ids() {
        assert_eq!(
            package_name_and_version("foo 0.1.0 (path+file:///foo)"),
            "foo 0.1.0"
        );
        assert_eq!(
            package_name_and_version("path+file:///tmp/ws#foo@0.1.0"),
            "foo 0.1.0"
        );
        assert_eq!(
            package_name_and_version("path+file:///tmp/foo#0.1.0"),
            "foo 0.1.0"
        );
        assert_eq!(
            package_name_and_version(
                "registry+https://github.com/rust-lang/crates.io-index#serde@1.0.0"
            ),
            "serde 1.0.0"
        );
        assert_eq!(
            package_name_and_version("git+https://github.com/a/bar?branch=dev#0.2.0"),
            "bar 0.2.0"
        );
    }

    #[test]
    fn manifest_locations() {
        assert!(is_manifest_path(strip_line_and_column(
            "second/Cargo.toml:7:1"
        )));
        assert!(is_manifest_path("Cargo.toml"));
        assert!(!is_manifest_path(strip_line_and_column("src/lib.rs:1:2")));
        assert!(GENERATED_SUMMARY_RE.is_match("`second` (manifest) generated 1 warning"));
        assert!(GENERATED_SUMMARY_RE.is_match("`foo` (bin \"foo\") generated 2 warnings"));
    }

    #[test]
    fn task_name() {
        let event = |id: BuildEventId| StartEvent {
            id,
            parent_id: None,
            event_time: 0,
            message: String::new(),
        };
        assert_eq!(
            start_event_task_name(&event("foo 0.1.0 (path)".into())),
            Some("foo")
        );
        assert_eq!(
            start_event_task_name(&event("foo(bar)".into())),
            Some("foo")
        );
        assert_eq!(start_event_task_name(&event(BuildEventId::Object(1))), None);
    }
}
