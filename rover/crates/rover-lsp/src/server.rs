//! The main loop of the server.
//!
//! The main loop owns the database and applies every document change to it. Requests run on a
//! bounded worker pool, each with its own [`DbSnapshot`](rover_db::DbSnapshot). A change cancels
//! the snapshots of all running requests, which then answer with `RequestCancelled`; requests
//! that start after a change they were not sent for are cancelled the same way.
//!
//! Requests whose engine actions edit the database while computing their result (code action
//! and completion resolution, editing actions) run exclusively: the main loop handles no other
//! message until they finish, and their changes are rolled back through a
//! [`Sandbox`](crate::sandbox::Sandbox) before the edit is sent to the client.

use std::any::Any;
use std::ops::ControlFlow;
use std::panic::{self, AssertUnwindSafe};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::Context;
use crossbeam_channel::{Receiver, Sender, select, unbounded};
use lsp_types as lsp;
use lsp_types::notification::{self as notif, Notification as _};
use lsp_types::request::{self as req, Request as _};
use rover_base::cancel::Cancelled;
use rover_base::ids::FileId;
use rover_base::mod_tracker::Revision;
use rover_base::text::LineIndex;
use rover_base::vfs::VfsPath;
use rover_db::{Change, RoverDb};
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashMap;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::convert;
use crate::handlers::{
    self, Edited, EngineHooks, ExclusiveContext, LspError, RequestContext, SyncContext,
};
use crate::protocol::{
    CancelFlycheck, ClearFlycheck, Health, RunFlycheck, RunFlycheckParams,
    ServerStatusNotification, ServerStatusParams,
};
use crate::sandbox::Sandbox;
use crate::transport::{
    Connection, Message, Notification, Request, RequestId, Response, ResponseError, error_code,
};

/// The name the server reports in `initialize`.
pub const SERVER_NAME: &str = "rover";

/// Server-side commands of `workspace/executeCommand`.
pub const COMMANDS: &[&str] = &["rover.toggleCargoFeature", "rover.refreshCargo"];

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
    pub semantic_tokens_refresh: bool,
    pub inlay_hint_refresh: bool,
    pub code_lens_refresh: bool,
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
        semantic_tokens_provider: Some(
            lsp::SemanticTokensServerCapabilities::SemanticTokensOptions(
                lsp::SemanticTokensOptions {
                    work_done_progress_options: lsp::WorkDoneProgressOptions::default(),
                    legend: convert::semantic_tokens_legend(),
                    range: Some(true),
                    full: Some(lsp::SemanticTokensFullOptions::Bool(true)),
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
            "rover": { "protocolVersion": 1 },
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
    };
    Ok(server.run())
}

type Job = Box<dyn FnOnce() + Send>;

/// Analysis recurses deeply on some code.
const WORKER_STACK_SIZE: usize = 32 * 1024 * 1024;

/// The threads running requests. Plain threads rather than a work-stealing pool: a worker
/// holding a database snapshot must never pick up another request while the engine waits for
/// its own parallel work.
struct WorkerPool {
    sender: Sender<Job>,
}

impl WorkerPool {
    fn new(threads: usize) -> anyhow::Result<WorkerPool> {
        let (sender, receiver) = unbounded::<Job>();
        for index in 0..threads {
            let receiver = receiver.clone();
            std::thread::Builder::new()
                .name(format!("rover-lsp-worker-{index}"))
                .stack_size(WORKER_STACK_SIZE)
                .spawn(move || {
                    for job in receiver {
                        if let Err(payload) = panic::catch_unwind(AssertUnwindSafe(job)) {
                            tracing::error!("a worker job panicked: {}", panic_message(&*payload));
                        }
                    }
                })
                .context("failed to start the worker pool")?;
        }
        Ok(WorkerPool { sender })
    }

    fn spawn(&self, job: impl FnOnce() + Send + 'static) {
        if self.sender.send(Box::new(job)).is_err() {
            tracing::error!("the worker pool is gone");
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
        diagnostics: Vec<lsp::Diagnostic>,
    },
    Status(ServerStatusParams),
    Refresh,
    ShowMessage(lsp::ShowMessageParams),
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
                self.respond(Response::ok(request.id, ()));
            }
            (State::Running, _) => handlers::dispatch(&mut RequestDispatcher {
                server: self,
                request: Some(request),
            }),
        }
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
                self.hooks.cancel_flycheck(&self.db);
                Ok(())
            }
            ClearFlycheck::METHOD => {
                self.hooks.clear_flycheck(&self.db);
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
            } => {
                let is_current = generation == self.diagnostics_generation
                    && self
                        .documents
                        .get(&uri)
                        .is_some_and(|document| document.version == version);
                if is_current {
                    self.notify::<notif::PublishDiagnostics>(lsp::PublishDiagnosticsParams {
                        uri,
                        diagnostics,
                        version: Some(version),
                    });
                }
            }
            Task::Status(status) => {
                if self.client.server_status_notification {
                    self.notify::<ServerStatusNotification>(status);
                }
            }
            Task::Refresh => self.refresh(),
            Task::ShowMessage(params) => self.notify::<notif::ShowMessage>(params),
        }
    }

    /// Ends the exclusive request `id`; the diagnostics are recomputed if it changed the
    /// database in between.
    fn finish_exclusive(&mut self, id: &RequestId) {
        if let Some((exclusive, revision)) = &self.exclusive
            && exclusive == id
        {
            let changed = *revision != self.db.revisions().global_rev();
            self.exclusive = None;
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
        let notifier = Notifier {
            sender: self.task_sender.clone(),
            status_reported: Arc::new(AtomicBool::new(false)),
        };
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

    fn apply_change(&mut self, change: Change) {
        if let Err(error) = self.db.apply_change(change) {
            tracing::error!("failed to apply a change: {error}");
        }
    }

    fn did_open(&mut self, params: lsp::DidOpenTextDocumentParams) {
        let document = params.text_document;
        let Some(path) = vfs_path(&document.uri) else {
            return;
        };
        let mut change = Change::new();
        change.set_file_text(path.clone(), document.text);
        self.apply_change(change);
        let file_id = self.db.vfs().intern(&path);
        self.documents.insert(
            document.uri,
            OpenDocument {
                file_id,
                path,
                version: document.version,
            },
        );
        self.update_diagnostics();
    }

    fn did_change(&mut self, params: lsp::DidChangeTextDocumentParams) {
        let uri = params.text_document.uri;
        let Some(document) = self.documents.get(&uri) else {
            tracing::warn!("`didChange` for a document that is not open: {uri}");
            return;
        };
        let file_id = document.file_id;
        let mut text = self
            .db
            .file_text(file_id)
            .map(|text| text.to_string())
            .unwrap_or_default();
        let mut change = Change::new();
        for content_change in params.content_changes {
            match content_change.range {
                Some(range) => {
                    let line_index = LineIndex::new(&text);
                    let range = match convert::text_range(&line_index, range) {
                        Ok(range) => range,
                        Err(error) => {
                            tracing::error!("invalid change of {uri}: {error}");
                            return;
                        }
                    };
                    let edit = TextEdit::replace(range, content_change.text);
                    text = edit.apply(&text);
                    change.edit_file(file_id, edit);
                }
                None => {
                    text = content_change.text;
                    change.set_file_text(document.path.clone(), text.as_str());
                }
            }
        }
        if let Some(document) = self.documents.get_mut(&uri) {
            document.version = params.text_document.version;
        }
        self.apply_change(change);
        self.update_diagnostics();
    }

    fn did_close(&mut self, params: lsp::DidCloseTextDocumentParams) {
        let uri = params.text_document.uri;
        let Some(document) = self.documents.remove(&uri) else {
            return;
        };
        if document.path.is_local() {
            let mut change = Change::new();
            change.remove_overlay(document.path);
            self.apply_change(change);
        }
        self.notify::<notif::PublishDiagnostics>(lsp::PublishDiagnosticsParams {
            uri,
            diagnostics: Vec::new(),
            version: None,
        });
        self.update_diagnostics();
    }

    fn did_save(&mut self, params: lsp::DidSaveTextDocumentParams) {
        if let Some(document) = self.documents.get(&params.text_document.uri) {
            self.hooks.did_save(&self.db, document.file_id);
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
        self.hooks.run_flycheck(&self.db, file_id);
    }

    /// Recomputes the diagnostics of all open documents.
    fn update_diagnostics(&mut self) {
        self.diagnostics_generation += 1;
        let generation = self.diagnostics_generation;
        let revision = self.db.revisions().global_rev();
        for (uri, document) in &self.documents {
            let uri = uri.clone();
            let file_id = document.file_id;
            let version = document.version;
            let db = self.db.clone();
            let hooks = self.hooks.clone();
            let client = self.client.clone();
            let sender = self.task_sender.clone();
            self.pool.spawn(move || {
                let diagnostics = execute(&db, &*hooks, &client, revision, "diagnostics", |cx| {
                    let line_index = cx.line_index(file_id)?;
                    Ok(cx
                        .hooks
                        .diagnostics(cx.db, file_id)
                        .iter()
                        .filter_map(|annotation| convert::diagnostic(&line_index, annotation))
                        .collect())
                });
                match diagnostics {
                    Ok(diagnostics) => {
                        let _ = sender.send(Task::Diagnostics {
                            generation,
                            uri,
                            version,
                            diagnostics,
                        });
                    }
                    Err(error) if error.code == error_code::REQUEST_CANCELLED => {
                        tracing::debug!("the diagnostics of {uri} were cancelled")
                    }
                    Err(error) => {
                        tracing::error!("failed to compute diagnostics of {uri}: {}", error.message)
                    }
                }
            });
        }
    }

    fn spawn_request(
        &mut self,
        id: RequestId,
        method: &'static str,
        compute: impl FnOnce(&RequestContext<'_, '_>) -> anyhow::Result<Outcome> + Send + 'static,
    ) {
        let cancelled = Arc::new(AtomicBool::new(false));
        self.requests.insert(
            id.clone(),
            InFlight {
                method,
                cancelled: cancelled.clone(),
            },
        );
        let revision = self.db.revisions().global_rev();
        let db = self.db.clone();
        let hooks = self.hooks.clone();
        let client = self.client.clone();
        let sender = self.task_sender.clone();
        self.pool.spawn(move || {
            if cancelled.load(Ordering::Acquire) {
                return;
            }
            let task = outcome_task(
                id,
                execute(&db, &*hooks, &client, revision, method, compute),
            );
            let _ = sender.send(task);
        });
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
        self.exclusive = Some((id.clone(), self.db.revisions().global_rev()));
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
        let sender = self.task_sender.clone();
        self.pool.spawn(move || {
            let cx = ExclusiveContext {
                sandbox: &sandbox,
                hooks: &*hooks,
                client: &client,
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

fn cancelled_error() -> ResponseError {
    ResponseError {
        code: error_code::REQUEST_CANCELLED,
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

/// Runs `compute` with a fresh snapshot of the database, unless the database changed since
/// `revision`, when the request was sent.
fn execute<T>(
    db: &RoverDb,
    hooks: &dyn EngineHooks,
    client: &ClientConfig,
    revision: Revision,
    method: &str,
    compute: impl FnOnce(&RequestContext<'_, '_>) -> anyhow::Result<T>,
) -> Result<T, ResponseError> {
    let snapshot = db.snapshot();
    if db.revisions().global_rev() != revision {
        return Err(cancelled_error());
    }
    let cx = RequestContext {
        db: &snapshot,
        hooks,
        client,
    };
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| snapshot.run(|_| compute(&cx))));
    match outcome {
        Ok(Ok(Ok(value))) => Ok(value),
        Ok(Ok(Err(error))) => Err(response_error(method, error)),
        Ok(Err(Cancelled)) => Err(cancelled_error()),
        Err(payload) => Err(panic_error(method, payload.as_ref())),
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

type SyncHandler<R> = for<'a, 'b> fn(
    &'a SyncContext<'b>,
    <R as lsp::request::Request>::Params,
) -> anyhow::Result<<R as lsp::request::Request>::Result>;

impl RequestDispatcher<'_> {
    /// Handles the request on a worker thread.
    pub(crate) fn on<R: lsp::request::Request>(&mut self, handler: Handler<R>) -> &mut Self {
        if let Some((id, params)) = self.parse::<R>() {
            self.server.spawn_request(id, R::METHOD, move |cx| {
                handler(cx, params).map(|result| Outcome::Response(to_value(result)))
            });
        }
        self
    }

    /// Handles the request on a worker thread; an edit it produces is applied by the client
    /// before the request is answered.
    pub(crate) fn on_edit<R: lsp::request::Request>(
        &mut self,
        handler: EditHandler<R>,
    ) -> &mut Self {
        if let Some((id, params)) = self.parse::<R>() {
            self.server.spawn_request(id, R::METHOD, move |cx| {
                edited_outcome(handler(cx, params)?)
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

    /// Handles the request on the main loop.
    pub(crate) fn on_sync<R: lsp::request::Request>(
        &mut self,
        handler: SyncHandler<R>,
    ) -> &mut Self {
        if let Some((id, params)) = self.parse::<R>() {
            let cx = SyncContext {
                db: &self.server.db,
                hooks: &*self.server.hooks,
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
