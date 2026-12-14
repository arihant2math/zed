//! The main loop of the server.
//!
//! The main loop owns the database and applies every document change to it. Requests run on a
//! bounded worker pool, each with its own [`DbSnapshot`](rover_db::DbSnapshot). A change cancels
//! the snapshots of all running requests, which then answer with `ContentModified`; requests
//! that start after a change they were not sent for are cancelled the same way. The engine
//! also writes to the database on its own, e.g. to store the macro expansions a change led to:
//! such a write cancels the snapshots too, but the requests it interrupts run again.
//!
//! Requests whose engine actions edit the database while computing their result (code action
//! and completion resolution, editing actions) run exclusively: the main loop handles no other
//! message until they finish, and their changes are rolled back through a
//! [`Sandbox`](crate::sandbox::Sandbox) before the edit is sent to the client.

use std::any::Any;
use std::ops::ControlFlow;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use anyhow::Context;
use crossbeam_channel::{Receiver, Sender, TryRecvError, select, select_biased, unbounded};
use lsp_types as lsp;
use lsp_types::notification::{self as notif, Notification as _};
use lsp_types::request::{self as req, Request as _};
use parking_lot::{Condvar, Mutex};
use rover_base::cancel::{CancellationSource, Cancelled};
use rover_base::ids::FileId;
use rover_base::mod_tracker::Revision;
use rover_base::text::{LineIndex, TextSize};
use rover_base::vfs::VfsPath;
use rover_db::{Change, RoverDb};
use rover_ide::framework::Annotation;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::{FxHashMap, FxHashSet};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::config::{self, InitializationOptions};
use crate::convert;
use crate::handlers::console::FinishedExecution;
use crate::handlers::{
    self, Edited, EngineHooks, ExclusiveContext, LspError, RequestContext, SlowContext, SyncContext,
};
use crate::protocol::{
    Banner, BannerState, BannerStateParams, CancelFlycheck, ClearFlycheck, FLYCHECK_PROGRESS_TOKEN,
    Health, LinterStatusNotification, REFRESH_CARGO_COMMAND, RunFlycheck, RunFlycheckParams,
    ServerStatusNotification, ServerStatusParams, SuggestedRefactoringNotification,
    SuggestedRefactoringParams, TOGGLE_CARGO_FEATURE_COMMAND, UnusedImportsData,
};
use crate::published::{PublishedDiagnostics, RangedDiagnostic};
use crate::sandbox::Sandbox;
use crate::state::{SharedState, SuggestedRefactoring};
use crate::transport::{
    Connection, Message, Notification, Request, RequestId, Response, ResponseError, error_code,
};

/// The name the server reports in `initialize`.
pub const SERVER_NAME: &str = "rover";

/// Server-side commands of `workspace/executeCommand`.
pub const COMMANDS: &[&str] = &[TOGGLE_CARGO_FEATURE_COMMAND, REFRESH_CARGO_COMMAND];

/// Files whose changes on disk the client is asked to report.
const WATCHED_FILES: &[&str] = &[
    "**/*.rs",
    "**/Cargo.toml",
    "**/Cargo.lock",
    "**/rust-toolchain",
    "**/rust-toolchain.toml",
    "**/.cargo/config.toml",
    "**/build.rs",
];

#[derive(Debug, Clone)]
pub struct ServerOptions {
    /// The size of the pool running requests.
    pub worker_threads: usize,
}

impl Default for ServerOptions {
    fn default() -> ServerOptions {
        let threads = std::thread::available_parallelism().map_or(2, |it| it.get());
        ServerOptions {
            worker_threads: threads.clamp(2, 8),
        }
    }
}

/// The client capabilities the server adapts its answers to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientConfig {
    pub link_support: bool,
    pub line_folding_only: bool,
    pub hierarchical_document_symbols: bool,
    pub server_status_notification: bool,
    pub watched_files_dynamic_registration: bool,
    pub snippet_support: bool,
    pub semantic_tokens: bool,
    pub semantic_tokens_refresh: bool,
    pub inlay_hint_refresh: bool,
    pub code_lens_refresh: bool,
    pub work_done_progress: bool,
}

impl ClientConfig {
    pub fn new(capabilities: &lsp::ClientCapabilities) -> ClientConfig {
        let text_document = capabilities.text_document.as_ref();
        let experimental = capabilities.experimental.as_ref();
        let workspace = capabilities.workspace.as_ref();
        ClientConfig {
            link_support: text_document
                .and_then(|it| it.definition.as_ref())
                .and_then(|it| it.link_support)
                .unwrap_or(false),
            line_folding_only: text_document
                .and_then(|it| it.folding_range.as_ref())
                .and_then(|it| it.line_folding_only)
                .unwrap_or(false),
            hierarchical_document_symbols: text_document
                .and_then(|it| it.document_symbol.as_ref())
                .and_then(|it| it.hierarchical_document_symbol_support)
                .unwrap_or(false),
            server_status_notification: experimental
                .and_then(|it| it.get("serverStatusNotification"))
                .and_then(Value::as_bool)
                .unwrap_or(false),
            watched_files_dynamic_registration: workspace
                .and_then(|it| it.did_change_watched_files.as_ref())
                .and_then(|it| it.dynamic_registration)
                .unwrap_or(false),
            snippet_support: text_document
                .and_then(|it| it.completion.as_ref())
                .and_then(|it| it.completion_item.as_ref())
                .and_then(|it| it.snippet_support)
                .unwrap_or(false),
            semantic_tokens: text_document.is_some_and(|it| it.semantic_tokens.is_some()),
            semantic_tokens_refresh: workspace
                .and_then(|it| it.semantic_tokens.as_ref())
                .and_then(|it| it.refresh_support)
                .unwrap_or(false),
            inlay_hint_refresh: workspace
                .and_then(|it| it.inlay_hint.as_ref())
                .and_then(|it| it.refresh_support)
                .unwrap_or(false),
            code_lens_refresh: workspace
                .and_then(|it| it.code_lens.as_ref())
                .and_then(|it| it.refresh_support)
                .unwrap_or(false),
            work_done_progress: capabilities
                .window
                .as_ref()
                .and_then(|it| it.work_done_progress)
                .unwrap_or(false),
        }
    }
}

pub fn server_capabilities() -> lsp::ServerCapabilities {
    lsp::ServerCapabilities {
        position_encoding: Some(lsp::PositionEncodingKind::UTF16),
        text_document_sync: Some(lsp::TextDocumentSyncCapability::Options(
            lsp::TextDocumentSyncOptions {
                open_close: Some(true),
                change: Some(lsp::TextDocumentSyncKind::INCREMENTAL),
                will_save: None,
                will_save_wait_until: None,
                save: Some(lsp::TextDocumentSyncSaveOptions::SaveOptions(
                    lsp::SaveOptions {
                        include_text: Some(false),
                    },
                )),
            },
        )),
        completion_provider: Some(lsp::CompletionOptions {
            resolve_provider: Some(true),
            trigger_characters: Some([":", ".", "'", "(", "\""].map(str::to_owned).to_vec()),
            ..lsp::CompletionOptions::default()
        }),
        hover_provider: Some(lsp::HoverProviderCapability::Simple(true)),
        signature_help_provider: Some(lsp::SignatureHelpOptions {
            trigger_characters: Some(["(", ",", "<"].map(str::to_owned).to_vec()),
            retrigger_characters: None,
            work_done_progress_options: lsp::WorkDoneProgressOptions::default(),
        }),
        definition_provider: Some(lsp::OneOf::Left(true)),
        declaration_provider: Some(lsp::DeclarationCapability::Simple(true)),
        type_definition_provider: Some(lsp::TypeDefinitionProviderCapability::Simple(true)),
        implementation_provider: Some(lsp::ImplementationProviderCapability::Simple(true)),
        references_provider: Some(lsp::OneOf::Left(true)),
        document_highlight_provider: Some(lsp::OneOf::Left(true)),
        document_symbol_provider: Some(lsp::OneOf::Left(true)),
        workspace_symbol_provider: Some(lsp::OneOf::Left(true)),
        code_action_provider: Some(lsp::CodeActionProviderCapability::Options(
            lsp::CodeActionOptions {
                code_action_kinds: Some(vec![
                    lsp::CodeActionKind::QUICKFIX,
                    lsp::CodeActionKind::REFACTOR,
                    lsp::CodeActionKind::REFACTOR_EXTRACT,
                    lsp::CodeActionKind::REFACTOR_INLINE,
                    lsp::CodeActionKind::REFACTOR_REWRITE,
                    lsp::CodeActionKind::SOURCE_ORGANIZE_IMPORTS,
                ]),
                resolve_provider: Some(true),
                work_done_progress_options: lsp::WorkDoneProgressOptions::default(),
            },
        )),
        code_lens_provider: Some(lsp::CodeLensOptions {
            resolve_provider: Some(false),
        }),
        document_formatting_provider: Some(lsp::OneOf::Left(true)),
        document_range_formatting_provider: Some(lsp::OneOf::Left(true)),
        document_on_type_formatting_provider: Some(lsp::DocumentOnTypeFormattingOptions {
            first_trigger_character: "\n".to_owned(),
            more_trigger_character: Some(
                [".", "=", ">", "#", "\"", "{", ";", ":"]
                    .map(str::to_owned)
                    .to_vec(),
            ),
        }),
        rename_provider: Some(lsp::OneOf::Right(lsp::RenameOptions {
            prepare_provider: Some(true),
            work_done_progress_options: lsp::WorkDoneProgressOptions::default(),
        })),
        folding_range_provider: Some(lsp::FoldingRangeProviderCapability::Simple(true)),
        selection_range_provider: Some(lsp::SelectionRangeProviderCapability::Simple(true)),
        linked_editing_range_provider: Some(lsp::LinkedEditingRangeServerCapabilities::Simple(
            true,
        )),
        semantic_tokens_provider: Some(
            lsp::SemanticTokensServerCapabilities::SemanticTokensOptions(
                lsp::SemanticTokensOptions {
                    work_done_progress_options: lsp::WorkDoneProgressOptions::default(),
                    legend: convert::semantic_tokens_legend(),
                    range: Some(true),
                    full: Some(lsp::SemanticTokensFullOptions::Delta { delta: Some(true) }),
                },
            ),
        ),
        inlay_hint_provider: Some(lsp::OneOf::Right(
            lsp::InlayHintServerCapabilities::Options(lsp::InlayHintOptions {
                work_done_progress_options: lsp::WorkDoneProgressOptions::default(),
                resolve_provider: Some(false),
            }),
        )),
        call_hierarchy_provider: Some(lsp::CallHierarchyServerCapability::Simple(true)),
        execute_command_provider: Some(lsp::ExecuteCommandOptions {
            commands: COMMANDS.iter().map(|it| (*it).to_owned()).collect(),
            work_done_progress_options: lsp::WorkDoneProgressOptions::default(),
        }),
        workspace: Some(lsp::WorkspaceServerCapabilities {
            workspace_folders: Some(lsp::WorkspaceFoldersServerCapabilities {
                supported: Some(true),
                change_notifications: Some(lsp::OneOf::Left(true)),
            }),
            file_operations: None,
        }),
        experimental: Some(serde_json::json!({
            "externalDocs": true,
            "parentModule": true,
            "runnables": { "kinds": ["cargo", "shell"] },
            "rover": {
                "protocolVersion": 1,
                "customNotifications": true,
                "interactiveRefactorings": true,
            },
        })),
        ..lsp::ServerCapabilities::default()
    }
}

/// Lets the engine report its state to the client from any thread.
#[derive(Clone)]
pub struct Notifier {
    sender: Sender<Task>,
    status_reported: Arc<AtomicBool>,
}

impl Notifier {
    /// Reports the health of the server through `experimental/serverStatus`.
    pub fn status(&self, health: Health, quiescent: bool, message: Option<String>) {
        self.status_reported.store(true, Ordering::Release);
        let _ = self.sender.send(Task::Status(ServerStatusParams {
            health,
            quiescent,
            message,
        }));
    }

    /// The analysis results changed without a document change, e.g. once the project is
    /// loaded: recomputes the diagnostics and asks the client to refresh its views.
    pub fn refresh(&self) {
        let _ = self.sender.send(Task::Refresh);
    }

    pub fn show_message(&self, typ: lsp::MessageType, message: String) {
        let _ = self
            .sender
            .send(Task::ShowMessage(lsp::ShowMessageParams { typ, message }));
    }

    /// Sends a notification to the client.
    pub fn notify<N: lsp::notification::Notification>(&self, params: N::Params) {
        let _ = self
            .sender
            .send(Task::Notify(Notification::new(N::METHOD, params)));
    }

    pub(crate) fn console_executed(&self, session_id: &str, finished: FinishedExecution) {
        let _ = self.sender.send(Task::ConsoleExecuted {
            session_id: session_id.to_owned(),
            finished,
        });
    }
}

/// Runs the server until the client sends `exit` or disconnects. Returns whether the server
/// exited after a `shutdown` request.
pub fn run(
    connection: Connection,
    db: Arc<RoverDb>,
    hooks: Arc<dyn EngineHooks>,
    options: ServerOptions,
) -> anyhow::Result<bool> {
    let pool = WorkerPool::new(options.worker_threads.max(1))?;
    let (task_sender, task_receiver) = unbounded();
    let notifier = Notifier {
        sender: task_sender.clone(),
        status_reported: Arc::new(AtomicBool::new(false)),
    };
    let state = Arc::new(SharedState::new(notifier.clone()));
    let server = Server {
        sender: connection.sender,
        receiver: connection.receiver,
        db,
        hooks,
        pool,
        task_sender,
        task_receiver,
        state: State::Uninitialized,
        client: Arc::new(ClientConfig::default()),
        initialization_options: None,
        workspace_roots: Vec::new(),
        requests: FxHashMap::default(),
        outgoing: FxHashMap::default(),
        next_request_id: 0,
        documents: FxHashMap::default(),
        diagnostics_generation: 0,
        exclusive: None,
        changes: Arc::new(Changes::new()),
        notifier,
        shared: state.clone(),
        ignored_documents: FxHashSet::default(),
        flycheck: None,
        flycheck_generation: 0,
        flycheck_diagnostics: FxHashMap::default(),
        banners: Vec::new(),
    };
    let clean = server.run();
    state.consoles.stop_all();
    Ok(clean)
}

type Job = Box<dyn FnOnce() + Send>;

/// Analysis recurses deeply on some code.
const WORKER_STACK_SIZE: usize = 32 * 1024 * 1024;

/// The number of workers that never run background jobs, so that requests are answered while
/// the diagnostics of many documents are computed.
const INTERACTIVE_WORKERS: usize = 2;

/// How long background jobs wait for the requests that usually follow a change, such as a
/// completion while typing, so as not to compete with them.
const BACKGROUND_GRACE: Duration = Duration::from_millis(10);

/// The grace period of the diagnostics of an edited document, which come first after the
/// edited items are checked: long enough for the requests sent together with the change.
const EDITED_DIAGNOSTICS_GRACE: Duration = Duration::from_millis(3);

/// How long a background job waits at most for the requests in flight to be answered.
const MAX_BACKGROUND_WAIT: Duration = Duration::from_millis(200);

/// The threads running requests. Plain threads rather than a work-stealing pool: a worker
/// holding a database snapshot must never pick up another request while the engine waits for
/// its own parallel work.
///
/// Jobs come in two lanes: requests the client waits for, and background work (diagnostics,
/// banners). Workers always take a waiting request first, some of them never run background
/// jobs, and background jobs give way to requests in flight for a while before they start.
struct WorkerPool {
    interactive: Sender<Job>,
    background: Sender<BackgroundJob>,
    requests: Arc<RequestsInFlight>,
}

struct BackgroundJob {
    queued_at: Instant,
    grace: Duration,
    job: Job,
}

impl WorkerPool {
    fn new(threads: usize) -> anyhow::Result<WorkerPool> {
        let (interactive_sender, interactive) = unbounded::<Job>();
        let (background_sender, background) = unbounded::<BackgroundJob>();
        let requests = Arc::new(RequestsInFlight::default());
        let background_threads = threads.saturating_sub(INTERACTIVE_WORKERS).max(1);
        for index in 0..threads {
            let interactive = interactive.clone();
            let background = (index < background_threads).then(|| background.clone());
            let requests = requests.clone();
            std::thread::Builder::new()
                .name(format!("rover-lsp-worker-{index}"))
                .stack_size(WORKER_STACK_SIZE)
                .spawn(move || {
                    while let Some(job) = next_job(&interactive, background.as_ref(), &requests) {
                        if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(job)) {
                            tracing::error!("a worker job panicked: {}", panic_message(&*payload));
                        }
                    }
                })
                .context("failed to start the worker pool")?;
        }
        Ok(WorkerPool {
            interactive: interactive_sender,
            background: background_sender,
            requests,
        })
    }

    /// Runs a job the client waits for.
    fn spawn(&self, job: impl FnOnce() + Send + 'static) {
        let in_flight = RequestInFlight::new(self.requests.clone());
        let job = move || {
            let _in_flight = in_flight;
            job();
        };
        if self.interactive.send(Box::new(job)).is_err() {
            tracing::error!("the worker pool is gone");
        }
    }

    /// Runs a job in the background, once requests are answered.
    fn spawn_background(&self, job: impl FnOnce() + Send + 'static) {
        self.spawn_background_after(BACKGROUND_GRACE, job);
    }

    /// Runs a job in the background, once requests are answered, giving way to the requests
    /// that come within `grace`.
    fn spawn_background_after(&self, grace: Duration, job: impl FnOnce() + Send + 'static) {
        let job = BackgroundJob {
            queued_at: Instant::now(),
            grace,
            job: Box::new(job),
        };
        if self.background.send(job).is_err() {
            tracing::error!("the worker pool is gone");
        }
    }
}

/// The next job of a worker: a waiting request if there is one, otherwise whatever comes first.
/// `None` once the pool is gone.
fn next_job(
    interactive: &Receiver<Job>,
    background: Option<&Receiver<BackgroundJob>>,
    requests: &RequestsInFlight,
) -> Option<Job> {
    match interactive.try_recv() {
        Ok(job) => return Some(job),
        Err(TryRecvError::Disconnected) => return None,
        Err(TryRecvError::Empty) => {}
    }
    let Some(background) = background else {
        return interactive.recv().ok();
    };
    select_biased! {
        recv(interactive) -> job => job.ok(),
        recv(background) -> job => {
            let BackgroundJob {
                queued_at,
                grace,
                job,
            } = job.ok()?;
            requests.wait(queued_at + grace);
            Some(job)
        }
    }
}

/// The number of requests queued or running on the worker pool.
#[derive(Default)]
struct RequestsInFlight {
    count: Mutex<usize>,
    answered: Condvar,
}

impl RequestsInFlight {
    /// Waits for the grace period of a background job, until `grace_end`, then for the
    /// requests in flight to be answered, up to [`MAX_BACKGROUND_WAIT`].
    fn wait(&self, grace_end: Instant) {
        let deadline = Instant::now() + MAX_BACKGROUND_WAIT;
        let mut count = self.count.lock();
        loop {
            let now = Instant::now();
            if now >= deadline || (now >= grace_end && *count == 0) {
                return;
            }
            let until = if *count == 0 { grace_end } else { deadline };
            self.answered.wait_until(&mut count, until);
        }
    }
}

/// Counts a request in [`RequestsInFlight`] until dropped.
struct RequestInFlight(Arc<RequestsInFlight>);

impl RequestInFlight {
    fn new(requests: Arc<RequestsInFlight>) -> RequestInFlight {
        *requests.count.lock() += 1;
        RequestInFlight(requests)
    }
}

impl Drop for RequestInFlight {
    fn drop(&mut self) {
        let mut count = self.0.count.lock();
        *count -= 1;
        if *count == 0 {
            self.0.answered.notify_all();
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Uninitialized,
    Running,
    ShutDown,
}

struct InFlight {
    method: &'static str,
    cancelled: Arc<AtomicBool>,
}

enum Outgoing {
    ApplyEdit {
        reply_to: RequestId,
        applied: Value,
        rejected: Value,
    },
    Other {
        method: &'static str,
    },
}

struct OpenDocument {
    file_id: FileId,
    path: VfsPath,
    version: i32,
    /// The computation of diagnostics not published yet.
    diagnostics: Option<PendingDiagnostics>,
    /// The diagnostics of the whole document published last, followed through the edits
    /// since.
    published: Option<PublishedDiagnostics>,
    /// Whether the document changed since it was opened.
    edited: bool,
}

struct PendingDiagnostics {
    generation: u64,
    /// Set once a newer computation replaces this one, which is then skipped if it has not
    /// started yet.
    superseded: Arc<AtomicBool>,
    /// Whether the diagnostics were published, after which the computation still highlights
    /// the document.
    published: bool,
}

impl PendingDiagnostics {
    fn publish(mut self) {
        self.published = true;
    }
}

impl Drop for PendingDiagnostics {
    fn drop(&mut self) {
        if !self.published {
            self.superseded.store(true, Ordering::Release);
        }
    }
}

/// What a handler produced for a request.
enum Outcome {
    Response(Value),
    ApplyEdit {
        edit: lsp::WorkspaceEdit,
        label: Option<String>,
        applied: Value,
        rejected: Value,
    },
}

/// Results sent from the workers to the main loop.
enum Task {
    Response(Response),
    ApplyEdit {
        id: RequestId,
        edit: lsp::WorkspaceEdit,
        label: Option<String>,
        applied: Value,
        rejected: Value,
    },
    Diagnostics {
        generation: u64,
        uri: lsp::Url,
        version: i32,
        diagnostics: Vec<RangedDiagnostic>,
        /// Whether only the edited parts of the document were checked, the others keeping
        /// their published diagnostics.
        partial: bool,
    },
    Status(ServerStatusParams),
    Refresh,
    ShowMessage(lsp::ShowMessageParams),
    Notify(Notification),
    ConsoleExecuted {
        session_id: String,
        finished: FinishedExecution,
    },
    FlycheckFinished {
        generation: u64,
        duration_ms: u64,
        diagnostics: Option<FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>>,
    },
    Banners(Vec<Banner>),
    Suggested {
        uri: lsp::Url,
        file_id: FileId,
        suggestion: Option<(SuggestedRefactoring, lsp::Range)>,
    },
}

/// Tells computations whether a change made them obsolete: a change the client sent after
/// them, or an edit of the running exclusive request, which changes the database before it
/// restores the documents of the client. The other writes come from the engine itself, such
/// as the macro expansions or the Cargo projects a change led to, and leave computations
/// wanted.
struct Changes {
    /// The number of changes the client sent.
    sent: AtomicU64,
    /// The revision at which the running exclusive request started, [`Changes::NO_EXCLUSIVE`]
    /// if none runs.
    exclusive_since: AtomicU64,
}

impl Changes {
    const NO_EXCLUSIVE: u64 = u64::MAX;

    fn new() -> Changes {
        Changes {
            sent: AtomicU64::new(0),
            exclusive_since: AtomicU64::new(Changes::NO_EXCLUSIVE),
        }
    }
}

/// The changes a computation was requested after.
#[derive(Clone)]
struct Since {
    changes: Arc<Changes>,
    sent: u64,
}

impl Since {
    fn now(changes: &Arc<Changes>) -> Since {
        Since {
            changes: changes.clone(),
            sent: changes.sent.load(Ordering::Acquire),
        }
    }

    /// Whether the computation became obsolete. Called with a snapshot of `db`, which no
    /// exclusive request can edit while it is held.
    fn is_obsolete(&self, db: &RoverDb) -> bool {
        if self.changes.sent.load(Ordering::Acquire) != self.sent {
            return true;
        }
        let exclusive_since = self.changes.exclusive_since.load(Ordering::Acquire);
        exclusive_since != Changes::NO_EXCLUSIVE
            && db.revisions().global_rev() != Revision(exclusive_since)
    }
}

/// The external linter run in progress.
struct Flycheck {
    generation: u64,
    cancel: CancellationSource,
}

pub(crate) struct Server {
    sender: Sender<Message>,
    receiver: Receiver<Message>,
    db: Arc<RoverDb>,
    hooks: Arc<dyn EngineHooks>,
    pool: WorkerPool,
    task_sender: Sender<Task>,
    task_receiver: Receiver<Task>,
    state: State,
    client: Arc<ClientConfig>,
    initialization_options: Option<Value>,
    workspace_roots: Vec<VfsPath>,
    requests: FxHashMap<RequestId, InFlight>,
    outgoing: FxHashMap<RequestId, Outgoing>,
    next_request_id: i64,
    documents: FxHashMap<lsp::Url, OpenDocument>,
    diagnostics_generation: u64,
    /// The request running exclusively: no other message is handled until it is answered.
    exclusive: Option<(RequestId, Revision)>,
    changes: Arc<Changes>,
    notifier: Notifier,
    shared: Arc<SharedState>,
    /// Open TOML documents of other tools, left to other servers.
    ignored_documents: FxHashSet<lsp::Url>,
    flycheck: Option<Flycheck>,
    flycheck_generation: u64,
    /// The diagnostics of the last external linter run.
    flycheck_diagnostics: FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>,
    banners: Vec<Banner>,
}

impl Server {
    fn run(mut self) -> bool {
        loop {
            if self.exclusive.is_some() {
                if let Ok(task) = self.task_receiver.recv() {
                    self.handle_task(task);
                }
                continue;
            }
            select! {
                recv(self.receiver) -> message => {
                    let Ok(message) = message else {
                        tracing::warn!("the client disconnected without `exit`");
                        return false;
                    };
                    if let ControlFlow::Break(clean) = self.handle_message(message) {
                        return clean;
                    }
                }
                recv(self.task_receiver) -> task => {
                    if let Ok(task) = task {
                        self.handle_task(task);
                    }
                }
            }
        }
    }

    fn send(&self, message: impl Into<Message>) {
        if self.sender.send(message.into()).is_err() {
            tracing::warn!("failed to send a message: the client is gone");
        }
    }

    fn respond(&self, response: Response) {
        self.send(response);
    }

    fn notify<N: lsp::notification::Notification>(&self, params: N::Params) {
        self.send(Notification::new(N::METHOD, params));
    }

    fn send_request<R: lsp::request::Request>(&mut self, params: R::Params, outgoing: Outgoing) {
        self.next_request_id += 1;
        let id = RequestId::String(format!("rover-{}", self.next_request_id));
        self.outgoing.insert(id.clone(), outgoing);
        self.send(Request::new(id, R::METHOD, params));
    }

    fn handle_message(&mut self, message: Message) -> ControlFlow<bool> {
        match message {
            Message::Request(request) => self.handle_request(request),
            Message::Notification(notification) => return self.handle_notification(notification),
            Message::Response(response) => self.handle_response(response),
        }
        ControlFlow::Continue(())
    }

    fn handle_request(&mut self, request: Request) {
        match (self.state, request.method.as_str()) {
            (State::Uninitialized, req::Initialize::METHOD) => self.initialize(request),
            (State::Uninitialized, _) => self.respond(Response::err(
                request.id,
                error_code::SERVER_NOT_INITIALIZED,
                "the server is not initialized",
            )),
            (State::ShutDown, _) => self.respond(Response::err(
                request.id,
                error_code::INVALID_REQUEST,
                "the server is shutting down",
            )),
            (State::Running, req::Initialize::METHOD) => self.respond(Response::err(
                request.id,
                error_code::INVALID_REQUEST,
                "the server is already initialized",
            )),
            (State::Running, req::Shutdown::METHOD) => {
                self.state = State::ShutDown;
                self.cancel_in_flight_requests();
                self.cancel_flycheck();
                self.shared.consoles.stop_all();
                self.respond(Response::ok(request.id, ()));
            }
            (State::Running, _) if self.targets_ignored_document(&request) => {
                self.respond(Response::ok(request.id, Value::Null));
            }
            (State::Running, _) => handlers::dispatch(&mut RequestDispatcher {
                server: self,
                request: Some(request),
            }),
        }
    }

    /// Whether the request is about a TOML document of another tool.
    fn targets_ignored_document(&self, request: &Request) -> bool {
        let Some(uri) = request
            .params
            .get("textDocument")
            .and_then(|document| document.get("uri"))
            .and_then(Value::as_str)
            .and_then(|uri| lsp::Url::parse(uri).ok())
        else {
            return false;
        };
        if self.ignored_documents.contains(&uri) {
            return true;
        }
        !self.documents.contains_key(&uri)
            && convert::vfs_path(&uri).is_ok_and(|path| config::is_ignored_document(&path, None))
    }

    fn initialize(&mut self, request: Request) {
        let params: lsp::InitializeParams = match serde_json::from_value(request.params) {
            Ok(params) => params,
            Err(error) => {
                self.respond(Response::err(
                    request.id,
                    error_code::INVALID_PARAMS,
                    format!("invalid initialize params: {error}"),
                ));
                return;
            }
        };
        self.client = Arc::new(ClientConfig::new(&params.capabilities));
        let options = InitializationOptions::parse(params.initialization_options.as_ref());
        self.shared.linter.lock().options = options.external_linter;
        self.initialization_options = params.initialization_options;
        #[allow(deprecated)]
        let roots: Vec<lsp::Url> = match (params.workspace_folders, params.root_uri) {
            (Some(folders), _) if !folders.is_empty() => {
                folders.into_iter().map(|folder| folder.uri).collect()
            }
            (_, Some(root)) => vec![root],
            _ => Vec::new(),
        };
        self.workspace_roots = roots.iter().filter_map(vfs_path).collect();
        let result = lsp::InitializeResult {
            capabilities: server_capabilities(),
            server_info: Some(lsp::ServerInfo {
                name: SERVER_NAME.to_owned(),
                version: Some(env!("CARGO_PKG_VERSION").to_owned()),
            }),
        };
        self.state = State::Running;
        self.respond(Response::ok(request.id, result));
    }

    fn handle_notification(&mut self, notification: Notification) -> ControlFlow<bool> {
        let Notification { method, params } = notification;
        let method = method.as_str();
        if method == notif::Exit::METHOD {
            return ControlFlow::Break(self.state == State::ShutDown);
        }
        match self.state {
            State::Uninitialized => {
                tracing::warn!("dropping `{method}` sent before `initialize`");
                return ControlFlow::Continue(());
            }
            State::ShutDown => {
                tracing::warn!("dropping `{method}` sent after `shutdown`");
                return ControlFlow::Continue(());
            }
            State::Running => {}
        }
        let result = match method {
            notif::Initialized::METHOD => {
                self.initialized();
                Ok(())
            }
            notif::Cancel::METHOD => parse(params).map(|params| self.cancel_request(params)),
            notif::DidOpenTextDocument::METHOD => parse(params).map(|params| self.did_open(params)),
            notif::DidChangeTextDocument::METHOD => {
                parse(params).map(|params| self.did_change(params))
            }
            notif::DidCloseTextDocument::METHOD => {
                parse(params).map(|params| self.did_close(params))
            }
            notif::DidSaveTextDocument::METHOD => parse(params).map(|params| self.did_save(params)),
            notif::DidChangeWatchedFiles::METHOD => {
                parse(params).map(|params| self.did_change_watched_files(params))
            }
            notif::DidChangeWorkspaceFolders::METHOD => {
                parse(params).map(|params| self.did_change_workspace_folders(params))
            }
            notif::DidChangeConfiguration::METHOD => Ok(()),
            RunFlycheck::METHOD => parse(params).map(|params| self.run_flycheck(params)),
            CancelFlycheck::METHOD => {
                self.cancel_flycheck();
                Ok(())
            }
            ClearFlycheck::METHOD => {
                self.cancel_flycheck();
                self.clear_flycheck();
                Ok(())
            }
            _ => {
                if !method.starts_with("$/") {
                    tracing::debug!("ignoring unknown notification `{method}`");
                }
                Ok(())
            }
        };
        if let Err(error) = result {
            tracing::error!("failed to handle `{method}`: {error:#}");
        }
        ControlFlow::Continue(())
    }

    fn handle_response(&mut self, response: Response) {
        let Some(outgoing) = self.outgoing.remove(&response.id) else {
            tracing::warn!("response to an unknown request {}", response.id);
            return;
        };
        match outgoing {
            Outgoing::ApplyEdit {
                reply_to,
                applied,
                rejected,
            } => {
                let was_applied = response
                    .into_result()
                    .ok()
                    .and_then(|result| {
                        serde_json::from_value::<lsp::ApplyWorkspaceEditResponse>(result).ok()
                    })
                    .is_some_and(|result| result.applied);
                if self.requests.remove(&reply_to).is_some() {
                    let result = if was_applied { applied } else { rejected };
                    self.respond(Response::ok(reply_to, result));
                }
            }
            Outgoing::Other { method } => {
                if let Err(error) = response.into_result() {
                    tracing::warn!("`{method}` failed: {}", error.message);
                }
            }
        }
    }

    fn handle_task(&mut self, task: Task) {
        match task {
            Task::Response(response) => {
                self.finish_exclusive(&response.id);
                if self.requests.remove(&response.id).is_some() {
                    self.respond(response);
                }
            }
            Task::ApplyEdit {
                id,
                edit,
                label,
                applied,
                rejected,
            } => {
                self.finish_exclusive(&id);
                if !self.requests.contains_key(&id) {
                    return;
                }
                self.send_request::<req::ApplyWorkspaceEdit>(
                    lsp::ApplyWorkspaceEditParams { label, edit },
                    Outgoing::ApplyEdit {
                        reply_to: id,
                        applied,
                        rejected,
                    },
                );
            }
            Task::Diagnostics {
                generation,
                uri,
                version,
                diagnostics,
                partial,
            } => self.publish_diagnostics(generation, uri, version, diagnostics, partial),
            Task::Status(status) => {
                if self.client.server_status_notification {
                    self.notify::<ServerStatusNotification>(status);
                }
            }
            Task::Refresh => {
                self.refresh();
                self.update_banners();
            }
            Task::ShowMessage(params) => self.notify::<notif::ShowMessage>(params),
            Task::Notify(notification) => self.send(notification),
            Task::ConsoleExecuted {
                session_id,
                finished,
            } => self.hooks.console_executed(
                &self.db,
                &session_id,
                finished.command.as_deref(),
                finished.success,
            ),
            Task::FlycheckFinished {
                generation,
                duration_ms,
                diagnostics,
            } => self.flycheck_finished(generation, duration_ms, diagnostics),
            Task::Banners(banners) => {
                if banners != self.banners {
                    self.banners = banners.clone();
                    self.notify::<BannerState>(BannerStateParams { banners });
                }
            }
            Task::Suggested {
                uri,
                file_id,
                suggestion,
            } => self.suggested_refactoring(uri, file_id, suggestion),
        }
    }

    fn notify_linter_status(&self) {
        let params = self.shared.linter.lock().params();
        self.notify::<LinterStatusNotification>(params);
    }

    fn flycheck_progress(&self, value: lsp::WorkDoneProgress) {
        if self.client.work_done_progress {
            self.notify::<notif::Progress>(lsp::ProgressParams {
                token: lsp::NumberOrString::String(FLYCHECK_PROGRESS_TOKEN.to_owned()),
                value: lsp::ProgressParamsValue::WorkDone(value),
            });
        }
    }

    fn end_flycheck_progress(&self) {
        self.flycheck_progress(lsp::WorkDoneProgress::End(lsp::WorkDoneProgressEnd {
            message: None,
        }));
    }

    /// Runs the external linter, cancelling the run in progress.
    fn start_flycheck(&mut self, file_id: Option<FileId>) {
        self.cancel_flycheck();
        self.flycheck_generation += 1;
        let generation = self.flycheck_generation;
        let cancel = CancellationSource::new();
        let token = cancel.token();
        self.flycheck = Some(Flycheck { generation, cancel });
        let options = {
            let mut linter = self.shared.linter.lock();
            linter.in_progress = true;
            linter.options.clone()
        };
        if self.client.work_done_progress {
            self.send_request::<req::WorkDoneProgressCreate>(
                lsp::WorkDoneProgressCreateParams {
                    token: lsp::NumberOrString::String(FLYCHECK_PROGRESS_TOKEN.to_owned()),
                },
                Outgoing::Other {
                    method: req::WorkDoneProgressCreate::METHOD,
                },
            );
        }
        self.flycheck_progress(lsp::WorkDoneProgress::Begin(lsp::WorkDoneProgressBegin {
            title: options.tool.title().to_owned(),
            cancellable: Some(true),
            message: None,
            percentage: None,
        }));
        self.notify_linter_status();
        let db = self.db.clone();
        let hooks = self.hooks.clone();
        let sender = self.task_sender.clone();
        let spawned = std::thread::Builder::new()
            .name("rover-flycheck".to_owned())
            .spawn(move || {
                let started = Instant::now();
                let diagnostics = panic::catch_unwind(AssertUnwindSafe(|| {
                    hooks.flycheck(&db, file_id, &options, &token)
                }))
                .unwrap_or_else(|payload| {
                    tracing::error!("the external linter panicked: {}", panic_message(&*payload));
                    None
                });
                let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
                let diagnostics = diagnostics.filter(|_| !token.is_cancelled());
                let _ = sender.send(Task::FlycheckFinished {
                    generation,
                    duration_ms,
                    diagnostics,
                });
            });
        if let Err(error) = spawned {
            tracing::error!("cannot start the external linter: {error}");
            self.cancel_flycheck();
        }
    }

    fn cancel_flycheck(&mut self) {
        let Some(flycheck) = self.flycheck.take() else {
            return;
        };
        flycheck.cancel.cancel();
        self.shared.linter.lock().in_progress = false;
        self.end_flycheck_progress();
        self.notify_linter_status();
    }

    fn flycheck_finished(
        &mut self,
        generation: u64,
        duration_ms: u64,
        diagnostics: Option<FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>>,
    ) {
        if self
            .flycheck
            .as_ref()
            .is_none_or(|flycheck| flycheck.generation != generation)
        {
            return;
        }
        self.flycheck = None;
        {
            let mut linter = self.shared.linter.lock();
            linter.in_progress = false;
            if diagnostics.is_some() {
                linter.report_duration(duration_ms);
            }
        }
        self.end_flycheck_progress();
        if let Some(diagnostics) = diagnostics {
            self.set_flycheck_diagnostics(diagnostics);
        }
        self.notify_linter_status();
    }

    fn clear_flycheck(&mut self) {
        self.set_flycheck_diagnostics(FxHashMap::default());
    }

    /// Replaces the diagnostics of the external linter, publishing them for the documents
    /// that are not open; the ones of open documents are merged with the other diagnostics.
    fn set_flycheck_diagnostics(&mut self, diagnostics: FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>) {
        *self.shared.unused_imports.lock() = diagnostics
            .iter()
            .filter_map(|(uri, diagnostics)| {
                let unused: Vec<lsp::Diagnostic> = diagnostics
                    .iter()
                    .filter(|diagnostic| UnusedImportsData::from_diagnostic(diagnostic).is_some())
                    .cloned()
                    .collect();
                (!unused.is_empty()).then(|| (uri.clone(), unused))
            })
            .collect();
        let old = std::mem::replace(&mut self.flycheck_diagnostics, diagnostics);
        let mut closed: Vec<&lsp::Url> = old
            .keys()
            .chain(self.flycheck_diagnostics.keys())
            .filter(|uri| !self.documents.contains_key(*uri))
            .collect();
        closed.sort();
        closed.dedup();
        for uri in closed {
            self.notify::<notif::PublishDiagnostics>(lsp::PublishDiagnosticsParams {
                uri: uri.clone(),
                diagnostics: self
                    .flycheck_diagnostics
                    .get(uri)
                    .cloned()
                    .unwrap_or_default(),
                version: None,
            });
        }
        self.update_diagnostics();
    }

    /// Recomputes the banners of the open documents.
    fn update_banners(&mut self) {
        let files: Vec<FileId> = self
            .documents
            .values()
            .map(|document| document.file_id)
            .collect();
        let since = Since::now(&self.changes);
        let db = self.db.clone();
        let hooks = self.hooks.clone();
        let client = self.client.clone();
        let shared = self.shared.clone();
        let sender = self.task_sender.clone();
        self.pool.spawn_background(move || {
            let banners = execute(&db, &*hooks, &client, &shared, &since, "banners", |cx| {
                Ok(cx.hooks.banners(cx.db, &files))
            });
            if let Ok(banners) = banners {
                let _ = sender.send(Task::Banners(banners));
            }
        });
    }

    /// Looks for a refactoring to suggest for the edit of `file_id` from `old_text`.
    fn suggest_refactoring(&mut self, uri: lsp::Url, file_id: FileId, old_text: Arc<str>) {
        let since = Since::now(&self.changes);
        let db = self.db.clone();
        let hooks = self.hooks.clone();
        let client = self.client.clone();
        let shared = self.shared.clone();
        let sender = self.task_sender.clone();
        self.pool.spawn(move || {
            let suggestion = execute(&db, &*hooks, &client, &shared, &since, "suggestion", |cx| {
                let Some(refactoring) = cx.hooks.suggested_refactoring(cx.db, file_id, &old_text)
                else {
                    return Ok(None);
                };
                let line_index = cx.line_index(refactoring.range.file_id)?;
                let range = convert::range(&line_index, refactoring.range.range);
                Ok(Some((refactoring, range)))
            });
            if let Ok(suggestion) = suggestion {
                let _ = sender.send(Task::Suggested {
                    uri,
                    file_id,
                    suggestion,
                });
            }
        });
    }

    fn suggested_refactoring(
        &mut self,
        uri: lsp::Url,
        file_id: FileId,
        suggestion: Option<(SuggestedRefactoring, lsp::Range)>,
    ) {
        let params = match suggestion {
            Some((refactoring, range)) => {
                let id = self.shared.next_id();
                let params = SuggestedRefactoringParams::Suggested {
                    uri,
                    range,
                    id: id.clone(),
                    kind: refactoring.kind,
                    label: refactoring.label.clone(),
                    old_signature: refactoring.old_signature.clone(),
                    new_signature: refactoring.new_signature.clone(),
                    new_parameters: refactoring.new_parameters.clone(),
                };
                self.shared.suggested.lock().suggest(id, refactoring);
                params
            }
            None if self.shared.suggested.lock().clear(file_id) => {
                SuggestedRefactoringParams::Cleared { uri, cleared: true }
            }
            None => return,
        };
        self.notify::<SuggestedRefactoringNotification>(params);
    }

    /// Ends the exclusive request `id`; the diagnostics are recomputed if it changed the
    /// database in between.
    fn finish_exclusive(&mut self, id: &RequestId) {
        if let Some((exclusive, revision)) = &self.exclusive
            && exclusive == id
        {
            let changed = *revision != self.db.revisions().global_rev();
            self.exclusive = None;
            self.changes
                .exclusive_since
                .store(Changes::NO_EXCLUSIVE, Ordering::Release);
            if changed {
                self.update_diagnostics();
            }
        }
    }

    fn refresh(&mut self) {
        self.update_diagnostics();
        if self.client.semantic_tokens_refresh {
            self.send_request::<req::SemanticTokensRefresh>(
                (),
                Outgoing::Other {
                    method: req::SemanticTokensRefresh::METHOD,
                },
            );
        }
        if self.client.inlay_hint_refresh {
            self.send_request::<req::InlayHintRefreshRequest>(
                (),
                Outgoing::Other {
                    method: req::InlayHintRefreshRequest::METHOD,
                },
            );
        }
        if self.client.code_lens_refresh {
            self.send_request::<req::CodeLensRefresh>(
                (),
                Outgoing::Other {
                    method: req::CodeLensRefresh::METHOD,
                },
            );
        }
    }

    fn initialized(&mut self) {
        if self.client.watched_files_dynamic_registration {
            let options = lsp::DidChangeWatchedFilesRegistrationOptions {
                watchers: WATCHED_FILES
                    .iter()
                    .map(|glob| lsp::FileSystemWatcher {
                        glob_pattern: lsp::GlobPattern::String((*glob).to_owned()),
                        kind: None,
                    })
                    .collect(),
            };
            self.send_request::<req::RegisterCapability>(
                lsp::RegistrationParams {
                    registrations: vec![lsp::Registration {
                        id: "rover-watched-files".to_owned(),
                        method: notif::DidChangeWatchedFiles::METHOD.to_owned(),
                        register_options: Some(
                            serde_json::to_value(options).expect("registration options serialize"),
                        ),
                    }],
                },
                Outgoing::Other {
                    method: req::RegisterCapability::METHOD,
                },
            );
        }
        let notifier = self.notifier.clone();
        self.hooks.initialized(
            &self.db,
            &self.workspace_roots,
            self.initialization_options.as_ref(),
            &notifier,
        );
        if self.client.server_status_notification
            && !notifier.status_reported.load(Ordering::Acquire)
        {
            self.notify::<ServerStatusNotification>(ServerStatusParams {
                health: Health::Ok,
                quiescent: true,
                message: None,
            });
        }
        self.notify_linter_status();
    }

    fn cancel_request(&mut self, params: lsp::CancelParams) {
        let id = match params.id {
            lsp::NumberOrString::Number(id) => RequestId::Number(id.into()),
            lsp::NumberOrString::String(id) => RequestId::String(id),
        };
        if let Some(request) = self.requests.remove(&id) {
            request.cancelled.store(true, Ordering::Release);
            tracing::debug!("cancelled `{}` ({id})", request.method);
            self.respond(Response::err(
                id,
                error_code::REQUEST_CANCELLED,
                "the request was cancelled by the client",
            ));
        }
    }

    /// Answers every request still in flight: with its result if it is already computed, as
    /// cancelled otherwise.
    fn cancel_in_flight_requests(&mut self) {
        while let Ok(task) = self.task_receiver.try_recv() {
            if !matches!(task, Task::ApplyEdit { .. }) {
                self.handle_task(task);
            }
        }
        for (id, request) in std::mem::take(&mut self.requests) {
            request.cancelled.store(true, Ordering::Release);
            self.respond(Response::err(
                id,
                error_code::REQUEST_CANCELLED,
                "the server is shutting down",
            ));
        }
    }

    /// Applies `change` of the client, returning whether it may have changed the Rust structure.
    fn apply_change(&mut self, change: Change) -> bool {
        // Counted before the write cancels the computations it makes obsolete
        self.changes.sent.fetch_add(1, Ordering::AcqRel);
        match self.db.apply_change(change) {
            Ok(applied) => applied.rust_structure_changed,
            Err(error) => {
                tracing::error!("failed to apply a change: {error}");
                true
            }
        }
    }

    fn did_open(&mut self, params: lsp::DidOpenTextDocumentParams) {
        let document = params.text_document;
        let Some(path) = vfs_path(&document.uri) else {
            return;
        };
        if config::is_ignored_document(&path, Some(&document.language_id)) {
            self.ignored_documents.insert(document.uri);
            return;
        }
        let mut change = Change::new();
        change.set_file_text(path.clone(), document.text);
        let structure_changed = self.apply_change(change);
        let file_id = self.db.vfs().intern(&path);
        self.documents.insert(
            document.uri.clone(),
            OpenDocument {
                file_id,
                path,
                version: document.version,
                diagnostics: None,
                published: None,
                edited: false,
            },
        );
        self.hooks.did_open(&self.db, file_id);
        self.update_document_diagnostics(&document.uri, structure_changed);
        self.update_banners();
    }

    fn did_change(&mut self, params: lsp::DidChangeTextDocumentParams) {
        let uri = params.text_document.uri;
        if self.ignored_documents.contains(&uri) {
            return;
        }
        let Some(document) = self.documents.get(&uri) else {
            tracing::warn!("`didChange` for a document that is not open: {uri}");
            return;
        };
        let file_id = document.file_id;
        let old_text = self.db.file_text(file_id).unwrap_or_else(|| Arc::from(""));
        // The text once the changes so far are applied, if they changed it, and its line index
        let mut text: Option<String> = None;
        let mut line_index = self.db.line_index(file_id);
        let mut change = Change::new();
        // The replaced range and the length of the new text of every change, `None` for
        // changes replacing the whole text
        let mut edits = Vec::new();
        for content_change in params.content_changes {
            match content_change.range {
                Some(range) => {
                    let current = text.as_deref().unwrap_or(&old_text);
                    let index = line_index
                        .take()
                        .unwrap_or_else(|| Arc::new(LineIndex::new(current)));
                    let range = match convert::text_range(&index, range) {
                        Ok(range) => range,
                        Err(error) => {
                            tracing::error!("invalid change of {uri}: {error}");
                            return;
                        }
                    };
                    edits.push(Some((range, TextSize::of(content_change.text.as_str()))));
                    let edit = TextEdit::replace(range, content_change.text);
                    text = Some(edit.apply(current));
                    change.edit_file(file_id, edit);
                }
                None => {
                    edits.push(None);
                    line_index = None;
                    change.set_file_text(document.path.clone(), content_change.text.as_str());
                    text = Some(content_change.text);
                }
            }
        }
        if let Some(document) = self.documents.get_mut(&uri) {
            document.version = params.text_document.version;
            document.edited = true;
            for edit in edits {
                match (edit, &mut document.published) {
                    (Some((deleted, inserted)), Some(published)) => {
                        published.edit(deleted, inserted)
                    }
                    _ => document.published = None,
                }
            }
        }
        let structure_changed = self.apply_change(change);
        self.update_document_diagnostics(&uri, structure_changed);
        self.suggest_refactoring(uri, file_id, old_text);
    }

    fn did_close(&mut self, params: lsp::DidCloseTextDocumentParams) {
        let uri = params.text_document.uri;
        if self.ignored_documents.remove(&uri) {
            return;
        }
        let Some(document) = self.documents.remove(&uri) else {
            return;
        };
        self.shared.semantic_tokens.lock().remove(&uri);
        if self.shared.suggested.lock().clear(document.file_id) {
            self.notify::<SuggestedRefactoringNotification>(SuggestedRefactoringParams::Cleared {
                uri: uri.clone(),
                cleared: true,
            });
        }
        let structure_changed = document.path.is_local() && {
            let mut change = Change::new();
            change.remove_overlay(document.path);
            self.apply_change(change)
        };
        let diagnostics = self
            .flycheck_diagnostics
            .get(&uri)
            .cloned()
            .unwrap_or_default();
        self.notify::<notif::PublishDiagnostics>(lsp::PublishDiagnosticsParams {
            uri,
            diagnostics,
            version: None,
        });
        if structure_changed {
            self.update_diagnostics();
        } else {
            self.schedule_diagnostics(Vec::new());
        }
        self.update_banners();
    }

    fn did_save(&mut self, params: lsp::DidSaveTextDocumentParams) {
        let Some(file_id) = self
            .documents
            .get(&params.text_document.uri)
            .map(|document| document.file_id)
        else {
            return;
        };
        self.hooks.did_save(&self.db, file_id);
        if self.shared.linter.lock().options.run_on_the_fly {
            self.start_flycheck(Some(file_id));
        }
    }

    fn did_change_watched_files(&mut self, params: lsp::DidChangeWatchedFilesParams) {
        let mut change = Change::new();
        for event in params.changes {
            if let Some(path) = vfs_path(&event.uri) {
                change.reload_file(path);
            }
        }
        if change.is_empty() {
            return;
        }
        self.apply_change(change);
        self.update_diagnostics();
    }

    fn did_change_workspace_folders(&mut self, params: lsp::DidChangeWorkspaceFoldersParams) {
        let removed: Vec<VfsPath> = params
            .event
            .removed
            .iter()
            .filter_map(|folder| vfs_path(&folder.uri))
            .collect();
        self.workspace_roots.retain(|root| !removed.contains(root));
        for folder in &params.event.added {
            if let Some(root) = vfs_path(&folder.uri)
                && !self.workspace_roots.contains(&root)
            {
                self.workspace_roots.push(root);
            }
        }
        self.hooks
            .workspace_folders_changed(&self.db, &self.workspace_roots);
    }

    fn run_flycheck(&mut self, params: RunFlycheckParams) {
        let file_id = params
            .text_document
            .and_then(|document| self.documents.get(&document.uri))
            .map(|document| document.file_id);
        self.start_flycheck(file_id);
    }

    /// Recomputes the diagnostics of all open documents.
    fn update_diagnostics(&mut self) {
        let uris = self.documents.keys().cloned().collect();
        self.schedule_diagnostics(uris);
    }

    /// Recomputes the diagnostics of `uri` after a change of the document. The other documents
    /// follow if the change may affect them, i.e. if it changed the Rust structure.
    fn update_document_diagnostics(&mut self, uri: &lsp::Url, structure_changed: bool) {
        let mut uris = vec![uri.clone()];
        if structure_changed {
            uris.extend(self.documents.keys().filter(|other| *other != uri).cloned());
        }
        self.schedule_diagnostics(uris);
    }

    /// Recomputes the diagnostics of `uris` in this order, then those of the other documents
    /// whose diagnostics are not published yet: the change that led here cancels them.
    fn schedule_diagnostics(&mut self, mut uris: Vec<lsp::Url>) {
        let scheduled: FxHashSet<lsp::Url> = uris.iter().cloned().collect();
        uris.extend(
            self.documents
                .iter()
                .filter(|(uri, document)| {
                    document.diagnostics.is_some() && !scheduled.contains(*uri)
                })
                .map(|(uri, _)| uri.clone()),
        );
        for uri in uris {
            self.spawn_diagnostics(uri);
        }
    }

    /// Computes the diagnostics of `uri` in the background, superseding the computation in
    /// progress.
    fn spawn_diagnostics(&mut self, uri: lsp::Url) {
        let Some(document) = self.documents.get_mut(&uri) else {
            return;
        };
        self.diagnostics_generation += 1;
        let generation = self.diagnostics_generation;
        let superseded = Arc::new(AtomicBool::new(false));
        document.diagnostics = Some(PendingDiagnostics {
            generation,
            superseded: superseded.clone(),
            published: false,
        });
        let file_id = document.file_id;
        let version = document.version;
        let highlight = self.client.semantic_tokens && !document.edited;
        let published = document
            .published
            .clone()
            .filter(|published| !published.edited().is_empty());
        let since = Since::now(&self.changes);
        let db = self.db.clone();
        let hooks = self.hooks.clone();
        let client = self.client.clone();
        let shared = self.shared.clone();
        let sender = self.task_sender.clone();
        let grace = if published.is_some() {
            EDITED_DIAGNOSTICS_GRACE
        } else {
            BACKGROUND_GRACE
        };
        self.pool.spawn_background_after(grace, move || {
            if superseded.load(Ordering::Acquire) {
                return;
            }
            let send = |diagnostics, partial| {
                let _ = sender.send(Task::Diagnostics {
                    generation,
                    uri: uri.clone(),
                    version,
                    diagnostics,
                    partial,
                });
            };
            let report = |error: ResponseError| {
                if error.code == error_code::CONTENT_MODIFIED {
                    tracing::debug!("the diagnostics of {uri} were cancelled")
                } else {
                    tracing::error!("failed to compute diagnostics of {uri}: {}", error.message)
                }
            };
            let execute = |compute: &dyn Fn(&RequestContext<'_, '_>) -> anyhow::Result<_>| {
                execute(
                    &db,
                    &*hooks,
                    &client,
                    &shared,
                    &since,
                    "diagnostics",
                    |cx| {
                        // Not computed again after a write of the engine once superseded
                        if superseded.load(Ordering::Acquire) {
                            Cancelled::throw();
                        }
                        compute(cx)
                    },
                )
            };
            if let Some(published) = &published {
                let partial = execute(&|cx| {
                    let line_index = cx.line_index(file_id)?;
                    let edited = cx
                        .hooks
                        .edited_diagnostics(cx.db, file_id, published.edited());
                    Ok(edited.map(|(checked, annotations)| {
                        let fresh = ranged_diagnostics(&line_index, &annotations);
                        published.merge(&line_index, &checked, fresh)
                    }))
                });
                match partial {
                    Ok(Some(diagnostics)) => send(diagnostics, true),
                    Ok(None) => {}
                    Err(error) if error.code == error_code::CONTENT_MODIFIED => {
                        return report(error);
                    }
                    Err(error) => report(error),
                }
            }
            let diagnostics = execute(&|cx| {
                let line_index = cx.line_index(file_id)?;
                let annotations = cx.hooks.diagnostics(cx.db, file_id);
                Ok(Some(ranged_diagnostics(&line_index, &annotations)))
            });
            match diagnostics {
                Ok(diagnostics) => send(diagnostics.unwrap_or_default(), false),
                Err(error) => return report(error),
            }
            // Highlighting a document needs much of what its diagnostics computed, such as
            // the types inferred in macro expansions, which the caches of other files may
            // displace before the document is highlighted: its colors are cached now
            if highlight && !superseded.load(Ordering::Acquire) {
                let colors = execute(&|cx| {
                    cx.hooks.highlighting(cx.db, file_id, None);
                    Ok(None)
                });
                if let Err(error) = colors {
                    report(error);
                }
            }
        });
    }

    /// Publishes the diagnostics computed by [`Server::spawn_diagnostics`] unless a newer
    /// computation superseded them.
    fn publish_diagnostics(
        &mut self,
        generation: u64,
        uri: lsp::Url,
        version: i32,
        ranged: Vec<RangedDiagnostic>,
        partial: bool,
    ) {
        let Some(document) = self.documents.get_mut(&uri) else {
            return;
        };
        if document
            .diagnostics
            .as_ref()
            .is_none_or(|pending| pending.generation != generation)
        {
            return;
        }
        if !partial && let Some(pending) = document.diagnostics.take() {
            pending.publish();
        }
        if document.version != version {
            return;
        }
        let mut diagnostics: Vec<lsp::Diagnostic> = ranged
            .iter()
            .map(|(_, diagnostic)| diagnostic.clone())
            .collect();
        if !partial {
            document.published = Some(PublishedDiagnostics::new(ranged));
        }
        if let Some(flycheck) = self.flycheck_diagnostics.get(&uri) {
            let flycheck: Vec<lsp::Diagnostic> =
                deduplicated(&diagnostics, flycheck).cloned().collect();
            diagnostics.extend(flycheck);
        }
        self.notify::<notif::PublishDiagnostics>(lsp::PublishDiagnosticsParams {
            uri,
            diagnostics,
            version: Some(version),
        });
    }

    fn spawn_request(
        &mut self,
        id: RequestId,
        method: &'static str,
        compute: impl Fn(&RequestContext<'_, '_>) -> anyhow::Result<Outcome> + Send + 'static,
    ) {
        let cancelled = Arc::new(AtomicBool::new(false));
        self.requests.insert(
            id.clone(),
            InFlight {
                method,
                cancelled: cancelled.clone(),
            },
        );
        let since = Since::now(&self.changes);
        let db = self.db.clone();
        let hooks = self.hooks.clone();
        let client = self.client.clone();
        let shared = self.shared.clone();
        let sender = self.task_sender.clone();
        self.pool.spawn(move || {
            if cancelled.load(Ordering::Acquire) {
                return;
            }
            let task = outcome_task(
                id,
                execute(&db, &*hooks, &client, &shared, &since, method, compute),
            );
            let _ = sender.send(task);
        });
    }

    fn spawn_slow(
        &mut self,
        id: RequestId,
        method: &'static str,
        compute: impl FnOnce(&SlowContext<'_>) -> anyhow::Result<Outcome> + Send + 'static,
    ) {
        self.requests.insert(
            id.clone(),
            InFlight {
                method,
                cancelled: Arc::new(AtomicBool::new(false)),
            },
        );
        let db = self.db.clone();
        let hooks = self.hooks.clone();
        let client = self.client.clone();
        let shared = self.shared.clone();
        let sender = self.task_sender.clone();
        let spawned = std::thread::Builder::new()
            .name(format!("rover-lsp-{method}"))
            .spawn({
                let id = id.clone();
                move || {
                    let cx = SlowContext {
                        db: &db,
                        hooks: &*hooks,
                        client: &client,
                        state: &shared,
                    };
                    let outcome = match panic::catch_unwind(AssertUnwindSafe(|| compute(&cx))) {
                        Ok(Ok(outcome)) => Ok(outcome),
                        Ok(Err(error)) => Err(response_error(method, error)),
                        Err(payload) if payload.is::<Cancelled>() => Err(cancelled_error()),
                        Err(payload) => Err(panic_error(method, payload.as_ref())),
                    };
                    let _ = sender.send(outcome_task(id, outcome));
                }
            });
        if let Err(error) = spawned {
            self.requests.remove(&id);
            self.respond(Response::err(
                id,
                error_code::INTERNAL_ERROR,
                format!("cannot start `{method}`: {error}"),
            ));
        }
    }

    /// Runs `compute` on a worker thread with the database itself instead of a snapshot; no
    /// other message is handled until it finishes.
    fn spawn_exclusive(
        &mut self,
        id: RequestId,
        method: &'static str,
        compute: impl FnOnce(&ExclusiveContext<'_>) -> anyhow::Result<Outcome> + Send + 'static,
    ) {
        self.requests.insert(
            id.clone(),
            InFlight {
                method,
                cancelled: Arc::new(AtomicBool::new(false)),
            },
        );
        let revision = self.db.revisions().global_rev();
        self.exclusive = Some((id.clone(), revision));
        self.changes
            .exclusive_since
            .store(revision.0, Ordering::Release);
        let documents = self
            .documents
            .values()
            .filter_map(|document| {
                Some((document.path.clone(), self.db.file_text(document.file_id)?))
            })
            .collect();
        let sandbox = Sandbox::new(self.db.clone(), documents);
        let hooks = self.hooks.clone();
        let client = self.client.clone();
        let shared = self.shared.clone();
        let sender = self.task_sender.clone();
        self.pool.spawn(move || {
            let cx = ExclusiveContext {
                sandbox: &sandbox,
                hooks: &*hooks,
                client: &client,
                state: &shared,
            };
            let outcome = match panic::catch_unwind(AssertUnwindSafe(|| compute(&cx))) {
                Ok(Ok(outcome)) => Ok(outcome),
                Ok(Err(error)) => Err(response_error(method, error)),
                Err(payload) if payload.is::<Cancelled>() => Err(cancelled_error()),
                Err(payload) => Err(panic_error(method, payload.as_ref())),
            };
            let _ = sender.send(outcome_task(id, outcome));
        });
    }
}

fn vfs_path(uri: &lsp::Url) -> Option<VfsPath> {
    convert::vfs_path(uri)
        .inspect_err(|error| tracing::warn!("{error:#}"))
        .ok()
}

fn parse<P: DeserializeOwned>(params: Value) -> anyhow::Result<P> {
    serde_json::from_value(params).context("invalid params")
}

fn to_value(value: impl Serialize) -> Value {
    serde_json::to_value(value).expect("LSP results serialize to JSON")
}

/// The error of a request a change made obsolete: `ContentModified`, which clients drop
/// silently or retry, unlike the `RequestCancelled` they only expect for their own cancellations.
fn cancelled_error() -> ResponseError {
    ResponseError {
        code: error_code::CONTENT_MODIFIED,
        message: "the request was cancelled by a change".to_owned(),
        data: None,
    }
}

fn response_error(method: &str, error: anyhow::Error) -> ResponseError {
    let (code, message) = match error.downcast_ref::<LspError>() {
        Some(error) => (error.code, error.message.clone()),
        None => {
            tracing::error!("`{method}` failed: {error:#}");
            (error_code::INTERNAL_ERROR, format!("{error:#}"))
        }
    };
    ResponseError {
        code,
        message,
        data: None,
    }
}

fn panic_error(method: &str, payload: &(dyn Any + Send)) -> ResponseError {
    let message = panic_message(payload);
    tracing::error!("`{method}` panicked: {message}");
    ResponseError {
        code: error_code::INTERNAL_ERROR,
        message: format!("`{method}` panicked: {message}"),
        data: None,
    }
}

fn outcome_task(id: RequestId, outcome: Result<Outcome, ResponseError>) -> Task {
    match outcome {
        Ok(Outcome::Response(result)) => Task::Response(Response {
            id,
            result: Some(result),
            error: None,
        }),
        Ok(Outcome::ApplyEdit {
            edit,
            label,
            applied,
            rejected,
        }) => Task::ApplyEdit {
            id,
            edit,
            label,
            applied,
            rejected,
        },
        Err(error) => Task::Response(Response {
            id,
            result: None,
            error: Some(error),
        }),
    }
}

fn panic_message(payload: &(dyn Any + Send)) -> &str {
    payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("unknown panic")
}

/// Runs `compute` with a fresh snapshot of the database, unless a change made it obsolete
/// [`since`](Since) it was requested. When a write of the engine cancels the snapshot,
/// `compute` runs again once the write is done.
fn execute<T>(
    db: &RoverDb,
    hooks: &dyn EngineHooks,
    client: &ClientConfig,
    state: &SharedState,
    since: &Since,
    method: &str,
    compute: impl Fn(&RequestContext<'_, '_>) -> anyhow::Result<T>,
) -> Result<T, ResponseError> {
    loop {
        let snapshot = db.snapshot();
        if since.is_obsolete(db) {
            return Err(cancelled_error());
        }
        let cx = RequestContext {
            db: &snapshot,
            hooks,
            client,
            state,
        };
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| snapshot.run(|_| compute(&cx))));
        match outcome {
            Ok(Ok(Ok(value))) => return Ok(value),
            Ok(Ok(Err(error))) => return Err(response_error(method, error)),
            Ok(Err(Cancelled)) if snapshot.is_cancelled() => {
                tracing::debug!("`{method}` was interrupted by a write and runs again");
            }
            Ok(Err(Cancelled)) => return Err(cancelled_error()),
            Err(payload) => return Err(panic_error(method, payload.as_ref())),
        }
    }
}

/// Routes a request to the handler of its method.
pub(crate) struct RequestDispatcher<'s> {
    server: &'s mut Server,
    request: Option<Request>,
}

type Handler<R> = for<'a, 'b, 'c> fn(
    &'a RequestContext<'b, 'c>,
    <R as lsp::request::Request>::Params,
) -> anyhow::Result<<R as lsp::request::Request>::Result>;

type EditHandler<R> =
    for<'a, 'b, 'c> fn(
        &'a RequestContext<'b, 'c>,
        <R as lsp::request::Request>::Params,
    ) -> anyhow::Result<Edited<<R as lsp::request::Request>::Result>>;

type ExclusiveHandler<R> = for<'a, 'b> fn(
    &'a ExclusiveContext<'b>,
    <R as lsp::request::Request>::Params,
) -> anyhow::Result<<R as lsp::request::Request>::Result>;

type ExclusiveEditHandler<R> =
    for<'a, 'b> fn(
        &'a ExclusiveContext<'b>,
        <R as lsp::request::Request>::Params,
    ) -> anyhow::Result<Edited<<R as lsp::request::Request>::Result>>;

fn edited_outcome<T: Serialize>(edited: Edited<T>) -> anyhow::Result<Outcome> {
    Ok(match edited {
        Edited::Immediate(result) => Outcome::Response(to_value(result)),
        Edited::ApplyEdit {
            edit,
            label,
            applied,
            rejected,
        } => Outcome::ApplyEdit {
            edit,
            label,
            applied: to_value(applied),
            rejected: to_value(rejected),
        },
    })
}

type SlowHandler<R> = for<'a, 'b> fn(
    &'a SlowContext<'b>,
    <R as lsp::request::Request>::Params,
) -> anyhow::Result<<R as lsp::request::Request>::Result>;

type SyncHandler<R> = for<'a, 'b> fn(
    &'a SyncContext<'b>,
    <R as lsp::request::Request>::Params,
) -> anyhow::Result<<R as lsp::request::Request>::Result>;

impl RequestDispatcher<'_> {
    /// Handles the request on a worker thread.
    pub(crate) fn on<R>(&mut self, handler: Handler<R>) -> &mut Self
    where
        R: lsp::request::Request,
        R::Params: Clone,
    {
        if let Some((id, params)) = self.parse::<R>() {
            self.server.spawn_request(id, R::METHOD, move |cx| {
                handler(cx, params.clone()).map(|result| Outcome::Response(to_value(result)))
            });
        }
        self
    }

    /// Handles the request on a worker thread; an edit it produces is applied by the client
    /// before the request is answered.
    pub(crate) fn on_edit<R>(&mut self, handler: EditHandler<R>) -> &mut Self
    where
        R: lsp::request::Request,
        R::Params: Clone,
    {
        if let Some((id, params)) = self.parse::<R>() {
            self.server.spawn_request(id, R::METHOD, move |cx| {
                edited_outcome(handler(cx, params.clone())?)
            });
        }
        self
    }

    /// Handles the request on a worker thread with exclusive access to the database, for
    /// actions that edit it while computing their result.
    pub(crate) fn on_exclusive<R: lsp::request::Request>(
        &mut self,
        handler: ExclusiveHandler<R>,
    ) -> &mut Self {
        if let Some((id, params)) = self.parse::<R>() {
            self.server.spawn_exclusive(id, R::METHOD, move |cx| {
                handler(cx, params).map(|result| Outcome::Response(to_value(result)))
            });
        }
        self
    }

    /// Like [`RequestDispatcher::on_exclusive`] for requests whose edit is applied by the
    /// client before the request is answered.
    pub(crate) fn on_exclusive_edit<R: lsp::request::Request>(
        &mut self,
        handler: ExclusiveEditHandler<R>,
    ) -> &mut Self {
        if let Some((id, params)) = self.parse::<R>() {
            self.server.spawn_exclusive(id, R::METHOD, move |cx| {
                edited_outcome(handler(cx, params)?)
            });
        }
        self
    }

    /// Handles the request on a thread of its own, for requests waiting on processes or on
    /// the network.
    pub(crate) fn on_slow<R: lsp::request::Request>(
        &mut self,
        handler: SlowHandler<R>,
    ) -> &mut Self {
        if let Some((id, params)) = self.parse::<R>() {
            self.server.spawn_slow(id, R::METHOD, move |cx| {
                handler(cx, params).map(|result| Outcome::Response(to_value(result)))
            });
        }
        self
    }

    /// Handles the request on the main loop.
    pub(crate) fn on_sync<R: lsp::request::Request>(
        &mut self,
        handler: SyncHandler<R>,
    ) -> &mut Self {
        if let Some((id, params)) = self.parse::<R>() {
            let cx = SyncContext {
                db: &self.server.db,
                hooks: &*self.server.hooks,
                state: &self.server.shared,
            };
            let response = match handler(&cx, params) {
                Ok(result) => Response::ok(id, result),
                Err(error) => match error.downcast_ref::<LspError>() {
                    Some(error) => Response::err(id, error.code, error.message.clone()),
                    None => Response::err(id, error_code::INTERNAL_ERROR, format!("{error:#}")),
                },
            };
            self.server.respond(response);
        }
        self
    }

    pub(crate) fn finish(&mut self) {
        if let Some(request) = self.request.take() {
            tracing::debug!("unknown request `{}`", request.method);
            self.server.respond(Response::err(
                request.id,
                error_code::METHOD_NOT_FOUND,
                format!("unknown request `{}`", request.method),
            ));
        }
    }

    fn parse<R: lsp::request::Request>(&mut self) -> Option<(RequestId, R::Params)> {
        if self.request.as_ref()?.method != R::METHOD {
            return None;
        }
        let request = self.request.take()?;
        match serde_json::from_value(request.params) {
            Ok(params) => Some((request.id, params)),
            Err(error) => {
                self.server.respond(Response::err(
                    request.id,
                    error_code::INVALID_PARAMS,
                    format!("invalid params of `{}`: {error}", R::METHOD),
                ));
                None
            }
        }
    }
}

/// The diagnostics of `annotations` with their ranges.
fn ranged_diagnostics(line_index: &LineIndex, annotations: &[Annotation]) -> Vec<RangedDiagnostic> {
    annotations
        .iter()
        .filter_map(|annotation| {
            convert::diagnostic(line_index, annotation).map(|it| (annotation.range, it))
        })
        .collect()
}

/// The diagnostics of the linter that do not duplicate a diagnostic of the engine: one with
/// the same range and the same error code.
fn deduplicated<'a>(
    own: &'a [lsp::Diagnostic],
    flycheck: &'a [lsp::Diagnostic],
) -> impl Iterator<Item = &'a lsp::Diagnostic> + 'a {
    flycheck.iter().filter(|diagnostic| {
        diagnostic.code.is_none()
            || !own
                .iter()
                .any(|it| it.range == diagnostic.range && it.code == diagnostic.code)
    })
}

#[cfg(test)]
mod worker_pool_tests {
    use std::time::Duration;

    use crossbeam_channel::{bounded, unbounded};

    use super::WorkerPool;

    const TIMEOUT: Duration = Duration::from_secs(20);

    #[test]
    fn requests_are_answered_while_background_jobs_occupy_their_workers() {
        let pool = WorkerPool::new(3).unwrap();
        let (release, blocked) = bounded::<()>(0);
        for _ in 0..4 {
            let blocked = blocked.clone();
            pool.spawn_background(move || {
                let _ = blocked.recv();
            });
        }
        let (sender, answered) = unbounded();
        for request in 0..4 {
            let sender = sender.clone();
            pool.spawn(move || sender.send(request).unwrap());
        }
        let mut requests: Vec<i32> = (0..4)
            .map(|_| answered.recv_timeout(TIMEOUT).unwrap())
            .collect();
        requests.sort();
        assert_eq!(requests, [0, 1, 2, 3]);
        drop(release);
    }

    #[test]
    fn background_jobs_wait_for_requests_in_flight() {
        let pool = WorkerPool::new(4).unwrap();
        let (release, blocked) = bounded::<()>(0);
        let (started, request_started) = bounded(1);
        pool.spawn(move || {
            started.send(()).unwrap();
            let _ = blocked.recv();
        });
        request_started.recv_timeout(TIMEOUT).unwrap();
        let (sender, ran) = unbounded();
        pool.spawn_background(move || sender.send(()).unwrap());
        assert!(ran.recv_timeout(Duration::from_millis(50)).is_err());
        drop(release);
        ran.recv_timeout(TIMEOUT).unwrap();
    }
}
