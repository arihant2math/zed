//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/runconfig/buildtool/RsBuildEventsConverter.kt

use std::sync::{Arc, LazyLock};

use camino::{Utf8Path, Utf8PathBuf};
use regex::Regex;
use rover_base::bundle::RsBundle;
use rover_cargo::toolchain::impl_::RustcMessage;
use rover_cargo::util::ansi::AnsiEscapeDecoder;
use rustc_hash::FxHashSet;
use serde_json::Value;

use super::cargo_build_context::{BuildEventId, CargoBuildContextBase};

static PROGRESS_TOTAL_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(\d+)/(\d+)").expect("invalid regex"));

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
        todo!()
    }

    fn try_handle_rustc_artifact(&mut self, json_object: &Value) -> bool {
        todo!()
    }

    fn try_handle_cargo_message(
        &mut self,
        line: &str,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) -> bool {
        todo!()
    }

    fn handle_compiling_message(
        &mut self,
        original_message: &str,
        is_up_to_date: bool,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) {
        todo!()
    }

    fn handle_progress_message(
        &mut self,
        message: &str,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) {
        todo!()
    }

    fn handle_finished_message(
        &mut self,
        failed_task_name: Option<&str>,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) {
        todo!()
    }

    fn handle_problem_message(
        &mut self,
        kind: MessageEventKind,
        message: &str,
        detailed_message: Option<&str>,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) {
        todo!()
    }

    fn get_file_position(&self, message: &RustcMessage) -> Option<FilePosition> {
        todo!()
    }
}

impl BuildOutputParser for RsBuildEventsConverter {
    fn parse(
        &mut self,
        line: &str,
        reader: &mut dyn BuildOutputInstantReader,
        message_consumer: &mut dyn FnMut(BuildEvent),
    ) -> bool {
        todo!()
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

fn start_event_task_name(start_event: &StartEvent) -> Option<&str> {
    let BuildEventId::Text(id) = &start_event.id else {
        return None;
    };
    let id = id.split_once(' ').map_or(id.as_str(), |it| it.0);
    Some(id.split_once('(').map_or(id, |it| it.0).trim_end())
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
