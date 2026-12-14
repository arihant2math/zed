use std::collections::VecDeque;
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Sender, bounded};
use lsp_types as lsp;
use parking_lot::Mutex;
use rover_base::cancel::{CancellationToken, check_canceled_current};
use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::text::{LineIndex, TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_cargo::toolchain::impl_::rustc_message::RustcMessage;
use rover_db::edit::{FileSystemEdit, WorkspaceEdit};
use rover_db::{Change, DbSnapshot, RoverDb};
use rover_ide::framework::{
    Annotation, FilePosition, FileRange, HighlightRange, HighlightSeverity, NavigationTarget,
};
use rover_ide::runconfig::nextest::TestRunner;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::{FxHashMap, FxHashSet};
use serde_json::{Value, json};

use crate::config::{ExternalLinterOptions, InitializationOptions, OrganizeImportsOptions};
use crate::convert;
use crate::engine::project::ProjectModel;
use crate::engine::{actions, flycheck};
use crate::handlers::{EngineHooks, HoverResult, NoEngine, SourceChange};
use crate::protocol::{
    CargoRunnableArgs, ExpandedMacro, ExternalDocsUrls, Runnable, RunnableArgs, UnusedImportSpan,
    UnusedImportsData,
};
use crate::sandbox::Sandbox;
use crate::server::{Notifier, ServerOptions, run};
use crate::transport::{
    Connection, Message, Notification, Request, RequestId, Response, error_code,
};

const TIMEOUT: Duration = Duration::from_secs(20);
const MAIN_RS: &str = "file:///rover-lsp-test/src/main.rs";

fn url(text: &str) -> lsp::Url {
    lsp::Url::parse(text).unwrap()
}

// Transport

#[test]
fn messages_round_trip_through_framing() {
    let messages = vec![
        Message::Request(Request::new(
            RequestId::Number(1),
            "textDocument/hover",
            json!({"a": 1}),
        )),
        Message::Request(Request::new(RequestId::String("x".into()), "shutdown", ())),
        Message::Notification(Notification::new("initialized", json!({}))),
        Message::Response(Response::ok(RequestId::Number(2), json!(["é😀"]))),
        Message::Response(Response::ok(RequestId::Number(3), ())),
        Message::Response(Response::err(
            RequestId::Number(4),
            error_code::REQUEST_CANCELLED,
            "no",
        )),
    ];
    let mut buffer = Vec::new();
    for message in &messages {
        message.write(&mut buffer).unwrap();
    }
    let text = String::from_utf8(buffer.clone()).unwrap();
    assert!(text.starts_with("Content-Length: "));
    assert!(text.contains(r#""jsonrpc":"2.0""#));

    let mut reader = Cursor::new(buffer);
    let mut read = Vec::new();
    while let Some(message) = Message::read(&mut reader).unwrap() {
        read.push(message);
    }
    let null_result = Message::Response(Response {
        id: RequestId::Number(3),
        result: None,
        error: None,
    });
    let expected: Vec<Message> = messages
        .into_iter()
        .map(|message| match message {
            Message::Response(response) if response.result == Some(Value::Null) => {
                null_result.clone()
            }
            message => message,
        })
        .collect();
    assert_eq!(read, expected);
    let Message::Response(response) = &read[4] else {
        panic!("expected a response");
    };
    assert_eq!(response.clone().into_result(), Ok(Value::Null));
}

#[test]
fn reads_headers_leniently_and_reports_broken_frames() {
    let body = r#"{"jsonrpc":"2.0","method":"exit"}"#;
    let input = format!(
        "content-length: {}\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n{body}",
        body.len()
    );
    let mut reader = Cursor::new(input.into_bytes());
    assert_eq!(
        Message::read(&mut reader).unwrap(),
        Some(Message::Notification(Notification {
            method: "exit".into(),
            params: Value::Null,
        }))
    );
    assert_eq!(Message::read(&mut reader).unwrap(), None);

    let truncated = format!("Content-Length: {}\r\n\r\n{}", body.len() + 5, body);
    assert!(Message::read(&mut Cursor::new(truncated.into_bytes())).is_err());
    let missing_length = format!("Content-Type: x\r\n\r\n{body}");
    assert!(Message::read(&mut Cursor::new(missing_length.into_bytes())).is_err());
    let not_json = "Content-Length: 3\r\n\r\nfoo";
    assert!(Message::read(&mut Cursor::new(not_json.as_bytes().to_vec())).is_err());
}

#[test]
fn memory_connections_are_crossed() {
    let (server, client) = Connection::memory();
    client
        .sender
        .send(Notification::new("ping", ()).into())
        .unwrap();
    server
        .sender
        .send(Notification::new("pong", ()).into())
        .unwrap();
    let Message::Notification(ping) = server.receiver.recv().unwrap() else {
        panic!("expected a notification");
    };
    let Message::Notification(pong) = client.receiver.recv().unwrap() else {
        panic!("expected a notification");
    };
    assert_eq!(
        (ping.method.as_str(), pong.method.as_str()),
        ("ping", "pong")
    );
}

// Conversions

#[test]
fn positions_count_utf16_code_units() {
    let text = "aé😀b\nx";
    let line_index = LineIndex::new(text);
    let b = TextSize::new(7);
    assert_eq!(convert::offset(&line_index, lsp::Position::new(0, 4)), b);
    assert_eq!(convert::position(&line_index, b), lsp::Position::new(0, 4));
    assert_eq!(convert::offset(&line_index, lsp::Position::new(0, 3)), b);
    assert_eq!(
        convert::offset(&line_index, lsp::Position::new(0, 100)),
        TextSize::new(8)
    );
    assert_eq!(
        convert::offset(&line_index, lsp::Position::new(1, 1)),
        TextSize::of(text)
    );
    assert_eq!(
        convert::offset(&line_index, lsp::Position::new(7, 0)),
        TextSize::of(text)
    );
    assert!(
        convert::text_range(
            &line_index,
            lsp::Range::new(lsp::Position::new(1, 0), lsp::Position::new(0, 0))
        )
        .is_err()
    );
}

fn range(start: u32, end: u32) -> TextRange {
    TextRange::new(TextSize::new(start), TextSize::new(end))
}

fn legend_type(color: RsColor) -> u32 {
    let legend = convert::semantic_tokens_legend();
    let name = convert::semantic_token(color).0;
    legend
        .token_types
        .iter()
        .position(|it| it.as_str() == name)
        .unwrap() as u32
}

#[test]
fn semantic_token_edits_replace_the_tokens_between_common_prefix_and_suffix() {
    let token = |delta_start| lsp::SemanticToken {
        delta_line: 0,
        delta_start,
        length: 1,
        token_type: 0,
        token_modifiers_bitset: 0,
    };
    let old = [token(1), token(2), token(3), token(4)];
    assert_eq!(convert::semantic_token_edits(&old, &old), vec![]);
    let new = [token(1), token(5), token(6), token(4)];
    assert_eq!(
        convert::semantic_token_edits(&old, &new),
        vec![lsp::SemanticTokensEdit {
            start: 5,
            delete_count: 10,
            data: Some(vec![token(5), token(6)]),
        }]
    );
    let shorter = [token(1), token(4)];
    assert_eq!(
        convert::semantic_token_edits(&old, &shorter),
        vec![lsp::SemanticTokensEdit {
            start: 5,
            delete_count: 10,
            data: Some(vec![]),
        }]
    );
    let repeated = [token(1), token(1)];
    assert_eq!(
        convert::semantic_token_edits(&repeated[..1], &repeated),
        vec![lsp::SemanticTokensEdit {
            start: 5,
            delete_count: 0,
            data: Some(vec![token(1)]),
        }]
    );
}

#[test]
fn semantic_tokens_flatten_nested_highlights_and_split_lines() {
    let text = "unsafe { foo }\n/* a\nbc */";
    let line_index = LineIndex::new(text);
    let highlights = vec![
        HighlightRange {
            range: range(0, 14),
            color: RsColor::UnsafeCode,
        },
        HighlightRange {
            range: range(9, 12),
            color: RsColor::FunctionCall,
        },
        HighlightRange {
            range: range(0, 6),
            color: RsColor::KeywordUnsafe,
        },
        HighlightRange {
            range: range(15, 25),
            color: RsColor::BlockComment,
        },
    ];
    let tokens = convert::semantic_tokens(&line_index, highlights);
    let encoded: Vec<[u32; 4]> = tokens
        .data
        .iter()
        .map(|token| {
            [
                token.delta_line,
                token.delta_start,
                token.length,
                token.token_type,
            ]
        })
        .collect();
    let unsafe_code = legend_type(RsColor::UnsafeCode);
    assert_eq!(
        encoded,
        vec![
            [0, 0, 6, legend_type(RsColor::KeywordUnsafe)],
            [0, 6, 3, unsafe_code],
            [0, 3, 3, legend_type(RsColor::FunctionCall)],
            [0, 3, 2, unsafe_code],
            [1, 0, 4, legend_type(RsColor::BlockComment)],
            [1, 0, 5, legend_type(RsColor::BlockComment)],
        ]
    );
    let unsafe_modifiers = tokens.data[0].token_modifiers_bitset;
    let legend = convert::semantic_tokens_legend();
    let unsafe_bit = legend
        .token_modifiers
        .iter()
        .position(|it| it.as_str() == "unsafe")
        .unwrap();
    assert_eq!(unsafe_modifiers, 1 << unsafe_bit);
}

#[test]
fn legend_types_and_modifiers_are_unique() {
    let legend = convert::semantic_tokens_legend();
    let mut types: Vec<&str> = legend.token_types.iter().map(|it| it.as_str()).collect();
    let count = types.len();
    types.sort_unstable();
    types.dedup();
    assert_eq!(types.len(), count);
    for name in [
        "function",
        "method",
        "macro",
        "enumMember",
        "unsafeCode",
        "cfgDisabled",
    ] {
        assert!(types.contains(&name), "missing token type {name}");
    }
    assert!(legend.token_modifiers.len() <= 32);
}

fn db_with_file(path: &str, text: &str) -> (RoverDb, FileId) {
    let db = RoverDb::new();
    let path = VfsPath::new_local(path);
    let mut change = Change::new();
    change.set_file_text(path.clone(), text);
    db.apply_change(change).unwrap();
    let file_id = db.vfs().file_id(&path).unwrap();
    (db, file_id)
}

#[test]
fn workspace_edits_put_text_edits_before_file_operations() {
    let (db, file_id) = db_with_file("/rover-lsp-test/src/lib.rs", "mod a;\nfn é() {}\n");
    let mut edit = WorkspaceEdit::new();
    edit.add_text_edit(file_id, TextEdit::replace(range(10, 12), "x"))
        .unwrap();
    edit.add_file_system_edit(FileSystemEdit::Create {
        path: VfsPath::new_local("/rover-lsp-test/src/a.rs"),
        text: "pub fn f() {}".into(),
    });
    edit.add_file_system_edit(FileSystemEdit::Delete {
        path: VfsPath::new_local("/rover-lsp-test/src/b.rs"),
    });
    let converted = convert::workspace_edit(&db, &edit).unwrap();
    let json = serde_json::to_value(&converted).unwrap();
    assert_eq!(
        json,
        json!({
            "documentChanges": [
                {
                    "textDocument": { "uri": "file:///rover-lsp-test/src/lib.rs", "version": null },
                    "edits": [{
                        "range": { "start": { "line": 1, "character": 3 }, "end": { "line": 1, "character": 4 } },
                        "newText": "x"
                    }]
                },
                { "kind": "create", "uri": "file:///rover-lsp-test/src/a.rs" },
                {
                    "textDocument": { "uri": "file:///rover-lsp-test/src/a.rs", "version": null },
                    "edits": [{
                        "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                        "newText": "pub fn f() {}"
                    }]
                },
                {
                    "kind": "delete",
                    "uri": "file:///rover-lsp-test/src/b.rs",
                    "options": { "recursive": true, "ignoreIfNotExists": true }
                }
            ]
        })
    );
}

/// The text of `file_id` after the text edits of `edit`.
fn apply_workspace_edit(db: &RoverDb, file_id: FileId, edit: &lsp::WorkspaceEdit) -> String {
    let text = db.file_text(file_id).unwrap();
    let line_index = LineIndex::new(&text);
    let changes: Vec<&lsp::TextDocumentEdit> = match &edit.document_changes {
        Some(lsp::DocumentChanges::Edits(changes)) => changes.iter().collect(),
        Some(lsp::DocumentChanges::Operations(operations)) => operations
            .iter()
            .filter_map(|operation| match operation {
                lsp::DocumentChangeOperation::Edit(change) => Some(change),
                lsp::DocumentChangeOperation::Op(_) => None,
            })
            .collect(),
        None => panic!("no text edits in {edit:?}"),
    };
    let mut indels: Vec<(TextRange, String)> = changes
        .iter()
        .flat_map(|change| &change.edits)
        .map(|edit| match edit {
            lsp::OneOf::Left(edit) => edit,
            lsp::OneOf::Right(edit) => &edit.text_edit,
        })
        .map(|edit| {
            let start = convert::offset(&line_index, edit.range.start);
            let end = convert::offset(&line_index, edit.range.end);
            (TextRange::new(start, end), edit.new_text.clone())
        })
        .collect();
    indels.sort_by_key(|(range, _)| std::cmp::Reverse(range.start()));
    let mut result = text.to_string();
    for (range, new_text) in indels {
        result.replace_range(std::ops::Range::<usize>::from(range), &new_text);
    }
    result
}

#[test]
fn unused_imports_warnings_carry_every_reported_import() {
    let text = "use std::io::{Read, Write};\n";
    let message: RustcMessage = serde_json::from_value(json!({
        "message": "unused imports: `Read` and `Write`",
        "code": { "code": "unused_imports", "explanation": null },
        "level": "warning",
        "spans": [
            {
                "file_name": "src/lib.rs", "byte_start": 14, "byte_end": 18,
                "line_start": 1, "line_end": 1, "column_start": 15, "column_end": 19,
                "is_primary": true
            },
            {
                "file_name": "src/lib.rs", "byte_start": 20, "byte_end": 25,
                "line_start": 1, "line_end": 1, "column_start": 21, "column_end": 26,
                "is_primary": true
            }
        ]
    }))
    .unwrap();
    let data = flycheck::unused_imports_data(&message, "src/lib.rs", text).unwrap();
    assert_eq!(
        data.unused_imports,
        [
            UnusedImportSpan {
                start: 14,
                end: 18,
                text: "Read".to_owned()
            },
            UnusedImportSpan {
                start: 20,
                end: 25,
                text: "Write".to_owned()
            },
        ]
    );
    let diagnostic = lsp::Diagnostic {
        data: Some(serde_json::to_value(&data).unwrap()),
        ..lsp::Diagnostic::default()
    };
    assert_eq!(UnusedImportsData::from_diagnostic(&diagnostic), Some(data));
    assert_eq!(
        UnusedImportsData::from_diagnostic(&lsp::Diagnostic::default()),
        None
    );

    let dead_code: RustcMessage = serde_json::from_value(json!({
        "message": "function `f` is never used",
        "code": { "code": "dead_code", "explanation": null },
        "level": "warning",
        "spans": []
    }))
    .unwrap();
    assert_eq!(
        flycheck::unused_imports_data(&dead_code, "src/lib.rs", text),
        None
    );
}

#[test]
fn organize_imports_removes_imports_reported_by_the_external_linter() {
    let text = "use std::io::Result;\nuse std::collections::HashMap;\n\nuse crate::App;\n\npub struct App;\n\npub fn app() -> Result<App> {\n    Ok(App)\n}\n";
    let db = Arc::new(RoverDb::new());
    ProjectModel::install(&db);
    let path = VfsPath::new_local("/rover-lsp-test/src/lib.rs");
    let mut change = Change::new();
    change.set_file_text(path.clone(), text);
    db.apply_change(change).unwrap();
    let file_id = db.vfs().file_id(&path).unwrap();
    let start = text.find("std::collections::HashMap").unwrap() as u32;
    let reported = lsp::Diagnostic {
        source: Some(flycheck::FLYCHECK_SOURCE.to_owned()),
        data: Some(json!({
            "unusedImports": [
                { "start": start, "end": start + 25, "text": "std::collections::HashMap" }
            ]
        })),
        ..lsp::Diagnostic::default()
    };
    let options = InitializationOptions::default();
    let edit =
        actions::organize_imports(&db, file_id, std::slice::from_ref(&reported), &options).unwrap();
    assert_eq!(
        apply_workspace_edit(&db, file_id, &edit),
        "use std::io::Result;\n\nuse crate::App;\n\npub struct App;\n\npub fn app() -> Result<App> {\n    Ok(App)\n}\n"
    );

    let large = InitializationOptions {
        organize_imports: OrganizeImportsOptions {
            large_file_threshold: 1,
        },
        ..InitializationOptions::default()
    };
    let edit = actions::organize_imports(&db, file_id, &[reported], &large).unwrap();
    assert_eq!(
        apply_workspace_edit(&db, file_id, &edit),
        "use std::io::Result;\n\nuse crate::App;\n\npub struct App;\n\npub fn app() -> Result<App> {\n    Ok(App)\n}\n"
    );
    assert_eq!(actions::organize_imports(&db, file_id, &[], &large), None);
}

#[test]
fn urls_map_to_vfs_paths_and_back() {
    for text in [MAIN_RS, "memory:///src/lib.rs", "macro:///expansions/a.rs"] {
        let path = convert::vfs_path(&url(text)).unwrap();
        assert_eq!(convert::url(&path).unwrap().as_str(), text);
    }
    assert_eq!(
        convert::vfs_path(&url("file:///a/b%20c/main.rs")).unwrap(),
        VfsPath::new_local("/a/b c/main.rs")
    );
    assert!(convert::vfs_path(&url("untitled:Untitled-1")).is_err());
}

// Server

#[derive(Default)]
struct TestHooks {
    definition_started: Mutex<Option<Sender<()>>>,
    release_definition: AtomicBool,
    flychecks: AtomicUsize,
    roots: Mutex<Vec<VfsPath>>,
    highlighted: AtomicUsize,
}

impl EngineHooks for TestHooks {
    fn initialized(
        &self,
        _db: &Arc<RoverDb>,
        roots: &[VfsPath],
        _options: Option<&Value>,
        _notifier: &Notifier,
    ) {
        *self.roots.lock() = roots.to_vec();
    }

    fn diagnostics(&self, db: &DbSnapshot<'_>, file_id: FileId) -> Vec<Annotation> {
        let text = db.file_text(file_id).unwrap_or_default();
        text.match_indices("bad")
            .map(|(offset, word)| {
                let mut annotation = Annotation::new(
                    TextRange::at(TextSize::new(offset as u32), TextSize::of(word)),
                    HighlightSeverity::Error,
                    Some("bad word".to_owned()),
                );
                annotation.error_code = Some("E0308".into());
                annotation
            })
            .collect()
    }

    fn highlighting(
        &self,
        _db: &DbSnapshot<'_>,
        _file_id: FileId,
        _range: Option<TextRange>,
    ) -> Vec<HighlightRange> {
        self.highlighted.fetch_add(1, Ordering::SeqCst);
        Vec::new()
    }

    fn hover(&self, db: &DbSnapshot<'_>, position: FilePosition) -> Option<HoverResult> {
        Some(HoverResult {
            range: Some(TextRange::empty(position.offset)),
            markdown: db.file_text(position.file_id)?.to_string(),
        })
    }

    fn goto_definition(
        &self,
        _db: &DbSnapshot<'_>,
        _position: FilePosition,
    ) -> Vec<NavigationTarget> {
        if let Some(started) = self.definition_started.lock().take() {
            started.send(()).unwrap();
        }
        let deadline = Instant::now() + TIMEOUT;
        while !self.release_definition.load(Ordering::SeqCst) {
            check_canceled_current();
            assert!(Instant::now() < deadline, "the request was never cancelled");
            thread::sleep(Duration::from_millis(1));
        }
        Vec::new()
    }

    fn expand_macro(&self, _db: &DbSnapshot<'_>, _position: FilePosition) -> Option<ExpandedMacro> {
        Some(ExpandedMacro {
            name: "foo".into(),
            expansion: "fn generated() {}".into(),
        })
    }

    fn parent_module(&self, _db: &DbSnapshot<'_>, position: FilePosition) -> Vec<NavigationTarget> {
        let mut target = NavigationTarget::new(position.file_id, range(0, 11), "main");
        target.focus_range = Some(range(3, 7));
        vec![target]
    }

    fn external_docs(
        &self,
        _db: &DbSnapshot<'_>,
        _position: FilePosition,
    ) -> Option<ExternalDocsUrls> {
        Some(ExternalDocsUrls {
            web: Some("https://docs.rs/foo".into()),
            local: None,
        })
    }

    fn runnables(
        &self,
        _db: &DbSnapshot<'_>,
        _file_id: FileId,
        _offset: Option<TextSize>,
        _test_runner: Option<TestRunner>,
        _profile: Option<&str>,
    ) -> Vec<Runnable> {
        vec![Runnable {
            label: "test foo".into(),
            location: None,
            args: RunnableArgs::Cargo(CargoRunnableArgs {
                environment: Default::default(),
                cwd: "/rover-lsp-test".into(),
                override_cargo: None,
                workspace_root: None,
                cargo_args: vec!["test".into(), "foo".into()],
                executable_args: vec!["--exact".into()],
            }),
        }]
    }

    fn flycheck(
        &self,
        db: &Arc<RoverDb>,
        file_id: Option<FileId>,
        _options: &ExternalLinterOptions,
        _cancel: &CancellationToken,
    ) -> Option<FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>> {
        let file_id = file_id.expect("the flycheck of a document");
        self.flychecks.fetch_add(1, Ordering::SeqCst);
        let uri = convert::file_url(db, file_id).unwrap();
        let mut diagnostics = vec![lsp::Diagnostic {
            range: lsp::Range::default(),
            severity: Some(lsp::DiagnosticSeverity::WARNING),
            source: Some("rustc".to_owned()),
            message: "unused variable".to_owned(),
            ..lsp::Diagnostic::default()
        }];
        // Rover reports `E0308` at every `bad` as well
        let text = db.file_text(file_id).unwrap_or_default();
        let line_index = LineIndex::new(&text);
        for (offset, word) in text.match_indices("bad") {
            let range = convert::range(
                &line_index,
                TextRange::at(TextSize::new(offset as u32), TextSize::of(word)),
            );
            for code in ["E0308", "E0599"] {
                diagnostics.push(lsp::Diagnostic {
                    range,
                    severity: Some(lsp::DiagnosticSeverity::ERROR),
                    code: Some(lsp::NumberOrString::String(code.to_owned())),
                    source: Some("rustc".to_owned()),
                    message: format!("rustc {code}"),
                    ..lsp::Diagnostic::default()
                });
            }
        }
        Some(FxHashMap::from_iter([(uri, diagnostics)]))
    }

    fn join_lines(
        &self,
        sandbox: &Sandbox,
        file_id: FileId,
        ranges: &[TextRange],
    ) -> Option<SourceChange> {
        let text = sandbox.db().file_text(file_id)?;
        let start = usize::from(ranges.first()?.start());
        let newline = start + text[start..].find('\n')?;
        let newline = TextRange::at(TextSize::new(newline as u32), TextSize::of("\n"));
        let mut edit = WorkspaceEdit::new();
        edit.add_text_edit(file_id, TextEdit::replace(newline, " "))
            .ok()?;
        Some(SourceChange {
            edit,
            selection: Some(FileRange {
                file_id,
                range: TextRange::empty(newline.start()),
            }),
        })
    }
}

struct TestClient {
    connection: Connection,
    server: Option<thread::JoinHandle<anyhow::Result<bool>>>,
    next_id: i64,
    pending: VecDeque<Message>,
    timeout: Duration,
}

impl TestClient {
    fn start(hooks: Arc<dyn EngineHooks>) -> TestClient {
        TestClient::start_with_timeout(hooks, TIMEOUT)
    }

    /// A client waiting up to `timeout` for each message of the server.
    fn start_with_timeout(hooks: Arc<dyn EngineHooks>, timeout: Duration) -> TestClient {
        let (server, client) = Connection::memory();
        let server = thread::spawn(move || {
            run(
                server,
                Arc::new(RoverDb::new()),
                hooks,
                ServerOptions { worker_threads: 2 },
            )
        });
        TestClient {
            connection: client,
            server: Some(server),
            next_id: 0,
            pending: VecDeque::new(),
            timeout,
        }
    }

    /// A client that went through `initialize` and `initialized`.
    fn initialized(hooks: Arc<dyn EngineHooks>) -> TestClient {
        let mut client = TestClient::start(hooks);
        let response = client.request("initialize", initialize_params());
        assert!(response.error.is_none(), "{response:?}");
        client.notify("initialized", json!({}));
        let registration = client.client_request("client/registerCapability");
        client.reply(registration.id, Value::Null);
        let status = client.notification("experimental/serverStatus");
        assert_eq!(status, json!({ "health": "ok", "quiescent": true }));
        client
    }

    fn recv(&mut self) -> Message {
        self.connection
            .receiver
            .recv_timeout(self.timeout)
            .expect("the server did not answer in time")
    }

    fn send_request(&mut self, method: &str, params: Value) -> RequestId {
        self.next_id += 1;
        let id = RequestId::Number(self.next_id);
        self.connection
            .sender
            .send(Request::new(id.clone(), method, params).into())
            .unwrap();
        id
    }

    fn request(&mut self, method: &str, params: Value) -> Response {
        let id = self.send_request(method, params);
        self.response(&id)
    }

    fn result(&mut self, method: &str, params: Value) -> Value {
        let response = self.request(method, params);
        response
            .into_result()
            .unwrap_or_else(|error| panic!("`{method}` failed: {error:?}"))
    }

    fn error_code(&mut self, method: &str, params: Value) -> i32 {
        self.request(method, params)
            .error
            .unwrap_or_else(|| panic!("`{method}` unexpectedly succeeded"))
            .code
    }

    fn take(&mut self, matches: impl Fn(&Message) -> bool) -> Message {
        if let Some(index) = self.pending.iter().position(&matches) {
            return self.pending.remove(index).unwrap();
        }
        loop {
            let message = self.recv();
            if matches(&message) {
                return message;
            }
            self.pending.push_back(message);
        }
    }

    fn response(&mut self, id: &RequestId) -> Response {
        let Message::Response(response) =
            self.take(|message| matches!(message, Message::Response(it) if it.id == *id))
        else {
            unreachable!()
        };
        response
    }

    fn notification(&mut self, method: &str) -> Value {
        let Message::Notification(notification) = self
            .take(|message| matches!(message, Message::Notification(it) if it.method == method))
        else {
            unreachable!()
        };
        notification.params
    }

    fn client_request(&mut self, method: &str) -> Request {
        let Message::Request(request) =
            self.take(|message| matches!(message, Message::Request(it) if it.method == method))
        else {
            unreachable!()
        };
        request
    }

    /// The next `rover/linterStatus` with `inProgress` as given.
    fn linter_status(&mut self, in_progress: bool) -> Value {
        loop {
            let params = self.notification("rover/linterStatus");
            if params["inProgress"] == in_progress {
                return params;
            }
        }
    }

    /// The diagnostics published for `uri` at `version`, skipping earlier publications.
    fn diagnostics(&mut self, uri: &str, version: i32) -> Value {
        loop {
            let params = self.notification("textDocument/publishDiagnostics");
            if params["uri"] == uri && params["version"] == version {
                return params["diagnostics"].clone();
            }
        }
    }

    fn notify(&self, method: &str, params: Value) {
        self.connection
            .sender
            .send(Notification::new(method, params).into())
            .unwrap();
    }

    fn reply(&self, id: RequestId, result: Value) {
        self.connection
            .sender
            .send(Response::ok(id, result).into())
            .unwrap();
    }

    fn open(&mut self, uri: &str, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": { "uri": uri, "languageId": "rust", "version": 1, "text": text }
            }),
        );
    }

    /// The text of `uri` as seen by the server.
    fn text(&mut self, uri: &str) -> String {
        let hover = self.result(
            "textDocument/hover",
            json!({ "textDocument": { "uri": uri }, "position": { "line": 0, "character": 0 } }),
        );
        hover["contents"]["value"].as_str().unwrap().to_owned()
    }

    fn exit(mut self) -> bool {
        self.notify("exit", Value::Null);
        self.server.take().unwrap().join().unwrap().unwrap()
    }

    fn shutdown(mut self) -> bool {
        assert_eq!(self.result("shutdown", Value::Null), Value::Null);
        self.exit()
    }
}

fn initialize_params() -> Value {
    json!({
        "processId": null,
        "rootUri": "file:///rover-lsp-test",
        "capabilities": {
            "textDocument": {
                "definition": { "linkSupport": true },
                "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                "semanticTokens": {
                    "requests": { "full": { "delta": true } },
                    "tokenTypes": [],
                    "tokenModifiers": [],
                    "formats": ["relative"]
                }
            },
            "workspace": { "didChangeWatchedFiles": { "dynamicRegistration": true } },
            "experimental": { "serverStatusNotification": true }
        }
    })
}

fn position_params(uri: &str, line: u32, character: u32) -> Value {
    json!({ "textDocument": { "uri": uri }, "position": { "line": line, "character": character } })
}

#[test]
fn initialize_advertises_capabilities() {
    let mut client = TestClient::start(Arc::new(NoEngine));
    assert_eq!(
        client.error_code("textDocument/hover", position_params(MAIN_RS, 0, 0)),
        error_code::SERVER_NOT_INITIALIZED
    );
    let result = client.result("initialize", initialize_params());
    assert_eq!(result["serverInfo"]["name"], "rover");
    let capabilities = &result["capabilities"];
    assert_eq!(capabilities["positionEncoding"], "utf-16");
    assert_eq!(capabilities["textDocumentSync"]["change"], 2);
    assert_eq!(capabilities["textDocumentSync"]["openClose"], true);
    assert_eq!(capabilities["completionProvider"]["resolveProvider"], true);
    assert_eq!(capabilities["renameProvider"]["prepareProvider"], true);
    assert_eq!(capabilities["callHierarchyProvider"], true);
    assert_eq!(capabilities["inlayHintProvider"]["resolveProvider"], false);
    assert_eq!(
        capabilities["documentOnTypeFormattingProvider"]["firstTriggerCharacter"],
        "\n"
    );
    assert_eq!(
        capabilities["experimental"]["rover"],
        json!({ "protocolVersion": 1, "customNotifications": true, "interactiveRefactorings": true })
    );
    assert_eq!(capabilities["linkedEditingRangeProvider"], true);
    for provider in [
        "hoverProvider",
        "definitionProvider",
        "typeDefinitionProvider",
        "implementationProvider",
        "referencesProvider",
        "documentHighlightProvider",
        "documentSymbolProvider",
        "workspaceSymbolProvider",
        "documentFormattingProvider",
        "documentRangeFormattingProvider",
        "foldingRangeProvider",
        "selectionRangeProvider",
    ] {
        assert_eq!(capabilities[provider], true, "{provider}");
    }
    assert!(
        capabilities["executeCommandProvider"]["commands"]
            .as_array()
            .unwrap()
            .contains(&json!("rover.toggleCargoFeature"))
    );
    let token_types = capabilities["semanticTokensProvider"]["legend"]["tokenTypes"]
        .as_array()
        .unwrap();
    assert!(token_types.contains(&json!("function")));
    assert!(token_types.contains(&json!("enumMember")));
    assert_eq!(
        client.error_code("initialize", initialize_params()),
        error_code::INVALID_REQUEST
    );
    assert!(client.shutdown());
}

#[test]
fn exit_without_shutdown_is_unclean() {
    let client = TestClient::initialized(Arc::new(NoEngine));
    assert!(!client.exit());
}

#[test]
fn requests_after_shutdown_are_rejected() {
    let mut client = TestClient::initialized(Arc::new(NoEngine));
    assert_eq!(client.result("shutdown", Value::Null), Value::Null);
    assert_eq!(
        client.error_code("textDocument/hover", position_params(MAIN_RS, 0, 0)),
        error_code::INVALID_REQUEST
    );
    assert!(client.exit());
}

#[test]
fn initialized_passes_workspace_roots_to_hooks() {
    let hooks = Arc::new(TestHooks::default());
    let client = TestClient::initialized(hooks.clone());
    assert_eq!(
        *hooks.roots.lock(),
        vec![VfsPath::new_local("/rover-lsp-test")]
    );
    assert!(client.shutdown());
}

#[test]
fn did_open_publishes_diagnostics() {
    let mut client = TestClient::initialized(Arc::new(TestHooks::default()));
    client.open(MAIN_RS, "fn é😀() { bad }\n// bad");
    let diagnostics = client.diagnostics(MAIN_RS, 1);
    assert_eq!(
        diagnostics,
        json!([
            {
                "range": { "start": { "line": 0, "character": 11 }, "end": { "line": 0, "character": 14 } },
                "severity": 1,
                "code": "E0308",
                "codeDescription": { "href": "https://doc.rust-lang.org/error_codes/E0308.html" },
                "source": "rover",
                "message": "bad word"
            },
            {
                "range": { "start": { "line": 1, "character": 3 }, "end": { "line": 1, "character": 6 } },
                "severity": 1,
                "code": "E0308",
                "codeDescription": { "href": "https://doc.rust-lang.org/error_codes/E0308.html" },
                "source": "rover",
                "message": "bad word"
            }
        ])
    );

    client.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": MAIN_RS } }),
    );
    loop {
        let params = client.notification("textDocument/publishDiagnostics");
        if params["diagnostics"] == json!([]) {
            assert_eq!(params["uri"], MAIN_RS);
            break;
        }
    }
    assert!(client.shutdown());
}

#[test]
fn opened_documents_are_highlighted_after_their_diagnostics() {
    let hooks = Arc::new(TestHooks::default());
    let mut client = TestClient::initialized(hooks.clone());
    client.open(MAIN_RS, "fn main() { bad }\n");
    client.diagnostics(MAIN_RS, 1);
    let deadline = Instant::now() + TIMEOUT;
    while hooks.highlighted.load(Ordering::SeqCst) == 0 {
        assert!(
            Instant::now() < deadline,
            "the document was never highlighted"
        );
        thread::sleep(Duration::from_millis(1));
    }
    thread::sleep(Duration::from_millis(100));
    let highlighted = hooks.highlighted.load(Ordering::SeqCst);

    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": MAIN_RS, "version": 2 },
            "contentChanges": [{ "text": "fn main() { good }\n" }]
        }),
    );
    assert_eq!(client.diagnostics(MAIN_RS, 2), json!([]));
    thread::sleep(Duration::from_millis(100));
    assert_eq!(hooks.highlighted.load(Ordering::SeqCst), highlighted);
    assert!(client.shutdown());
}

#[test]
fn did_change_applies_incremental_utf16_edits() {
    let mut client = TestClient::initialized(Arc::new(TestHooks::default()));
    client.open(MAIN_RS, "fn main() {\n    let s = \"é😀\";\n}\n");
    client.diagnostics(MAIN_RS, 1);
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": MAIN_RS, "version": 2 },
            "contentChanges": [
                {
                    "range": { "start": { "line": 1, "character": 14 }, "end": { "line": 1, "character": 16 } },
                    "text": "!"
                },
                {
                    "range": { "start": { "line": 1, "character": 4 }, "end": { "line": 1, "character": 7 } },
                    "text": "let mut"
                },
                {
                    "range": { "start": { "line": 3, "character": 0 }, "end": { "line": 3, "character": 0 } },
                    "text": "// bad\n"
                }
            ]
        }),
    );
    let diagnostics = client.diagnostics(MAIN_RS, 2);
    assert_eq!(
        diagnostics[0]["range"]["start"],
        json!({ "line": 3, "character": 3 })
    );
    assert_eq!(
        client.text(MAIN_RS),
        "fn main() {\n    let mut s = \"é!\";\n}\n// bad\n"
    );

    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": MAIN_RS, "version": 3 },
            "contentChanges": [{ "text": "fn main() {}" }]
        }),
    );
    assert_eq!(client.diagnostics(MAIN_RS, 3), json!([]));
    assert_eq!(client.text(MAIN_RS), "fn main() {}");
    assert!(client.shutdown());
}

#[test]
fn did_change_cancels_running_requests() {
    let hooks = Arc::new(TestHooks::default());
    let mut client = TestClient::initialized(hooks.clone());
    client.open(MAIN_RS, "fn main() {}");
    client.diagnostics(MAIN_RS, 1);

    let (started_sender, started) = bounded(1);
    *hooks.definition_started.lock() = Some(started_sender);
    let id = client.send_request("textDocument/definition", position_params(MAIN_RS, 0, 3));
    started.recv_timeout(TIMEOUT).unwrap();
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": MAIN_RS, "version": 2 },
            "contentChanges": [{ "text": "fn main() { bad }" }]
        }),
    );
    let response = client.response(&id);
    assert_eq!(response.error.unwrap().code, error_code::CONTENT_MODIFIED);

    assert_eq!(client.diagnostics(MAIN_RS, 2).as_array().unwrap().len(), 1);
    assert_eq!(client.text(MAIN_RS), "fn main() { bad }");
    assert!(client.shutdown());
}

/// An engine storing what a change led to, like the macro expansions of the changed macro calls:
/// the first completion after `interrupt` is set is interrupted by a write of the engine.
#[derive(Default)]
struct WritingEngineHooks {
    db: Mutex<Option<Weak<RoverDb>>>,
    interrupt: AtomicBool,
    completions: AtomicUsize,
}

impl EngineHooks for WritingEngineHooks {
    fn initialized(
        &self,
        db: &Arc<RoverDb>,
        _roots: &[VfsPath],
        _options: Option<&Value>,
        _notifier: &Notifier,
    ) {
        *self.db.lock() = Some(Arc::downgrade(db));
    }

    fn completion(
        &self,
        db: &DbSnapshot<'_>,
        position: FilePosition,
        _context: Option<&lsp::CompletionContext>,
    ) -> Option<lsp::CompletionResponse> {
        self.completions.fetch_add(1, Ordering::SeqCst);
        if self.interrupt.swap(false, Ordering::SeqCst) {
            let engine_db = self.db.lock().clone().unwrap();
            thread::spawn(move || {
                if let Some(db) = engine_db.upgrade() {
                    db.inc_rust_structure_modification_count();
                }
            });
            let deadline = Instant::now() + TIMEOUT;
            loop {
                check_canceled_current();
                assert!(Instant::now() < deadline, "the engine never wrote");
                thread::sleep(Duration::from_millis(1));
            }
        }
        let text = db.file_text(position.file_id)?;
        Some(lsp::CompletionResponse::Array(
            text.split(|c: char| !c.is_alphanumeric())
                .filter(|word| !word.is_empty())
                .map(|word| lsp::CompletionItem::new_simple(word.to_owned(), String::new()))
                .collect(),
        ))
    }
}

#[test]
fn requests_sent_after_a_change_survive_writes_of_the_engine() {
    let hooks = Arc::new(WritingEngineHooks::default());
    let mut client = TestClient::initialized(hooks.clone());
    let uris = [
        MAIN_RS,
        "file:///rover-lsp-test/src/a.rs",
        "file:///rover-lsp-test/src/b.rs",
    ];
    for uri in uris {
        client.open(uri, "fn main() {}");
    }
    let mut published = FxHashSet::default();
    while published.len() < uris.len() {
        let params = client.notification("textDocument/publishDiagnostics");
        published.insert(params["uri"].as_str().unwrap().to_owned());
    }

    hooks.interrupt.store(true, Ordering::SeqCst);
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": MAIN_RS, "version": 2 },
            "contentChanges": [{
                "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 7 } },
                "text": "edited"
            }]
        }),
    );
    let id = client.send_request("textDocument/completion", position_params(MAIN_RS, 0, 9));
    let response = client.response(&id);
    assert_eq!(response.error, None);
    let labels: Vec<Value> = response
        .result
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["label"].clone())
        .collect();
    assert_eq!(labels, [json!("fn"), json!("edited")]);
    assert_eq!(hooks.completions.load(Ordering::SeqCst), 2);
    assert!(client.shutdown());
}

#[test]
fn client_can_cancel_requests() {
    let hooks = Arc::new(TestHooks::default());
    let mut client = TestClient::initialized(hooks.clone());
    client.open(MAIN_RS, "fn main() {}");

    let (started_sender, started) = bounded(1);
    *hooks.definition_started.lock() = Some(started_sender);
    let id = client.send_request("textDocument/definition", position_params(MAIN_RS, 0, 3));
    started.recv_timeout(TIMEOUT).unwrap();
    client.notify("$/cancelRequest", json!({ "id": id }));
    let response = client.response(&id);
    assert_eq!(response.error.unwrap().code, error_code::REQUEST_CANCELLED);

    // Releases the worker still computing the cancelled request.
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": MAIN_RS, "version": 2 },
            "contentChanges": [{ "text": "fn main() {}\n" }]
        }),
    );
    assert_eq!(client.text(MAIN_RS), "fn main() {}\n");
    assert!(client.shutdown());
}

#[test]
fn shutdown_answers_requests_in_flight() {
    let hooks = Arc::new(TestHooks::default());
    let mut client = TestClient::initialized(hooks.clone());
    client.open(MAIN_RS, "fn main() {}");

    let (started_sender, started) = bounded(1);
    *hooks.definition_started.lock() = Some(started_sender);
    let id = client.send_request("textDocument/definition", position_params(MAIN_RS, 0, 3));
    started.recv_timeout(TIMEOUT).unwrap();
    let shutdown = client.send_request("shutdown", Value::Null);
    let response = client.response(&id);
    assert_eq!(response.error.unwrap().code, error_code::REQUEST_CANCELLED);
    assert_eq!(client.response(&shutdown).into_result(), Ok(Value::Null));
    hooks.release_definition.store(true, Ordering::SeqCst);
    assert!(client.exit());
}

#[test]
fn rust_analyzer_extensions() {
    let hooks = Arc::new(TestHooks::default());
    let mut client = TestClient::initialized(hooks.clone());
    client.open(MAIN_RS, "fn main() {}\n");

    assert_eq!(
        client.result("rust-analyzer/expandMacro", position_params(MAIN_RS, 0, 3)),
        json!({ "name": "foo", "expansion": "fn generated() {}" })
    );
    assert_eq!(
        client.result("experimental/parentModule", position_params(MAIN_RS, 0, 3)),
        json!([{
            "targetUri": MAIN_RS,
            "targetRange": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 11 } },
            "targetSelectionRange": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 7 } }
        }])
    );
    assert_eq!(
        client.result("experimental/externalDocs", position_params(MAIN_RS, 0, 3)),
        json!({ "web": "https://docs.rs/foo", "local": null })
    );
    assert_eq!(
        client.result(
            "experimental/runnables",
            json!({ "textDocument": { "uri": MAIN_RS } })
        ),
        json!([{
            "label": "test foo",
            "kind": "cargo",
            "args": {
                "cwd": "/rover-lsp-test",
                "overrideCargo": null,
                "cargoArgs": ["test", "foo"],
                "executableArgs": ["--exact"]
            }
        }])
    );

    client.notify(
        "rust-analyzer/runFlycheck",
        json!({ "textDocument": { "uri": MAIN_RS } }),
    );
    client.linter_status(true);
    client.linter_status(false);
    assert_eq!(hooks.flychecks.load(Ordering::SeqCst), 1);
    let diagnostics = loop {
        let diagnostics = client.diagnostics(MAIN_RS, 1);
        if diagnostics != json!([]) {
            break diagnostics;
        }
    };
    assert_eq!(diagnostics[0]["message"], "unused variable");
    assert_eq!(diagnostics[0]["source"], "rustc");
    client.notify("rust-analyzer/cancelFlycheck", Value::Null);
    client.notify("rust-analyzer/clearFlycheck", Value::Null);
    assert_eq!(client.diagnostics(MAIN_RS, 1), json!([]));
    assert!(client.shutdown());
}

#[test]
fn flycheck_does_not_duplicate_own_diagnostics() {
    let hooks = Arc::new(TestHooks::default());
    let mut client = TestClient::initialized(hooks.clone());
    client.open(MAIN_RS, "fn main() { bad }\n");
    assert_eq!(client.diagnostics(MAIN_RS, 1)[0]["message"], "bad word");
    client.notify(
        "rust-analyzer/runFlycheck",
        json!({ "textDocument": { "uri": MAIN_RS } }),
    );
    let diagnostics = loop {
        let diagnostics = client.diagnostics(MAIN_RS, 1);
        if diagnostics.as_array().unwrap().len() > 1 {
            break diagnostics;
        }
    };
    let reported: Vec<(&str, &str)> = diagnostics
        .as_array()
        .unwrap()
        .iter()
        .map(|it| {
            (
                it["source"].as_str().unwrap(),
                it["message"].as_str().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        reported,
        [
            ("rover", "bad word"),
            ("rustc", "unused variable"),
            ("rustc", "rustc E0599"),
        ]
    );
    assert!(client.shutdown());
}

#[test]
fn rover_edit_requests_wait_for_the_client_to_apply_the_edit() {
    let mut client = TestClient::initialized(Arc::new(TestHooks::default()));
    client.open(MAIN_RS, "fn main() {\n}\n");
    let join_lines = json!({
        "textDocument": { "uri": MAIN_RS },
        "ranges": [{ "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 3 } }]
    });

    for applied in [true, false] {
        let id = client.send_request("rover/joinLines", join_lines.clone());
        let apply = client.client_request("workspace/applyEdit");
        assert_eq!(
            apply.params["edit"]["documentChanges"][0]["edits"],
            json!([{
                "range": { "start": { "line": 0, "character": 11 }, "end": { "line": 1, "character": 0 } },
                "newText": " "
            }])
        );
        client.reply(apply.id, json!({ "applied": applied }));
        let result = client.response(&id).into_result().unwrap();
        let expected = if applied {
            json!({
                "applied": true,
                "selection": { "start": { "line": 0, "character": 11 }, "end": { "line": 0, "character": 11 } }
            })
        } else {
            json!({ "applied": false })
        };
        assert_eq!(result, expected);
    }
    assert!(client.shutdown());
}

#[test]
fn requests_without_an_engine_get_empty_answers() {
    let mut client = TestClient::initialized(Arc::new(NoEngine));
    client.open(MAIN_RS, "fn main() {}\n");
    assert_eq!(client.diagnostics(MAIN_RS, 1), json!([]));
    let document = json!({ "textDocument": { "uri": MAIN_RS } });
    let selection =
        json!({ "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 2 } });

    assert_eq!(
        client.result("textDocument/hover", position_params(MAIN_RS, 0, 3)),
        Value::Null
    );
    assert_eq!(
        client.result("textDocument/definition", position_params(MAIN_RS, 0, 3)),
        Value::Null
    );
    let tokens = client.result("textDocument/semanticTokens/full", document.clone());
    assert_eq!(tokens["data"], json!([]));
    assert!(tokens["resultId"].is_string(), "{tokens}");
    assert_eq!(
        client.result("textDocument/documentSymbol", document.clone()),
        json!([])
    );
    assert_eq!(
        client.result("textDocument/foldingRange", document.clone()),
        json!([])
    );
    assert_eq!(
        client.result(
            "textDocument/formatting",
            json!({
                "textDocument": { "uri": MAIN_RS },
                "options": { "tabSize": 4, "insertSpaces": true }
            })
        ),
        Value::Null
    );
    assert_eq!(
        client.result(
            "textDocument/selectionRange",
            json!({
                "textDocument": { "uri": MAIN_RS },
                "positions": [{ "line": 0, "character": 3 }]
            })
        ),
        json!([{ "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 3 } } }])
    );
    assert_eq!(
        client.error_code(
            "textDocument/rename",
            json!({
                "textDocument": { "uri": MAIN_RS },
                "position": { "line": 0, "character": 3 },
                "newName": "foo"
            })
        ),
        error_code::REQUEST_FAILED
    );
    assert_eq!(
        client.result("rust-analyzer/expandMacro", position_params(MAIN_RS, 0, 3)),
        Value::Null
    );
    assert_eq!(
        client.result("experimental/runnables", document.clone()),
        json!([])
    );

    assert_eq!(
        client.result(
            "rover/expandMacro",
            json!({
                "textDocument": { "uri": MAIN_RS },
                "position": { "line": 0, "character": 3 },
                "recursive": true
            })
        ),
        Value::Null
    );
    assert_eq!(
        client.result("rover/gotoSuper", position_params(MAIN_RS, 0, 3)),
        json!({ "locations": [] })
    );
    assert_eq!(
        client.result(
            "rover/joinLines",
            json!({
                "textDocument": { "uri": MAIN_RS },
                "ranges": [selection]
            })
        ),
        json!({ "applied": false })
    );
    assert_eq!(
        client.result(
            "rover/moveStatement",
            json!({
                "textDocument": { "uri": MAIN_RS },
                "selection": selection,
                "direction": "down"
            })
        ),
        json!({ "applied": false })
    );
    assert_eq!(
        client.result(
            "rover/surroundWith/list",
            json!({
                "textDocument": { "uri": MAIN_RS },
                "selection": selection
            })
        ),
        json!({ "items": [] })
    );
    let prepared = client.result(
        "rover/refactoring/prepare",
        json!({
            "kind": "extractFunction",
            "textDocument": { "uri": MAIN_RS },
            "selection": selection
        }),
    );
    assert!(prepared["error"].is_string());
    let applied = client.result(
        "rover/refactoring/apply",
        json!({
            "sessionId": "1",
            "input": { "kind": "extractStructFields", "name": "foo" }
        }),
    );
    assert_eq!(applied["status"], "error");
    assert_eq!(
        client.result("rover/cargo/workspace", json!({})),
        json!({ "projects": [] })
    );
    assert_eq!(
        client.result("rover/cargo/refresh", json!({})),
        json!({ "started": false })
    );
    assert_eq!(
        client.result("rover/ssr/predefined", json!({})),
        json!({ "templates": [] })
    );
    assert_eq!(
        client.result(
            "rover/ssr/search",
            json!({
                "searchPattern": "foo($a)",
                "scope": "currentFile",
                "textDocument": { "uri": MAIN_RS }
            })
        ),
        json!({ "matches": [] })
    );
    assert_eq!(
        client.result(
            "rover/ssr/replace",
            json!({
                "searchPattern": "foo($a)",
                "replacePattern": "bar($a)",
                "matchIds": []
            })
        ),
        json!({ "replacedCount": 0 })
    );

    assert_eq!(
        client.error_code("rover/unknown", json!({})),
        error_code::METHOD_NOT_FOUND
    );
    assert_eq!(
        client.error_code("rover/moveStatement", json!({ "direction": "diagonal" })),
        error_code::INVALID_PARAMS
    );
    assert_eq!(
        client.error_code(
            "textDocument/hover",
            position_params("file:///unknown.rs", 0, 0)
        ),
        error_code::INTERNAL_ERROR
    );
    assert!(client.shutdown());
}

#[test]
fn custom_protocol_types_match_the_wire_format() {
    use crate::protocol::{
        ExtractStructFieldsData, Health, MacroExpansion, MacroKind, RefactoringPrepareData,
        RefactoringPrepareResult, ServerStatusParams,
    };

    assert_eq!(
        serde_json::to_value(ServerStatusParams {
            health: Health::Warning,
            quiescent: false,
            message: Some("no Cargo.toml".into()),
        })
        .unwrap(),
        json!({ "health": "warning", "quiescent": false, "message": "no Cargo.toml" })
    );
    assert_eq!(
        serde_json::to_value(MacroExpansion {
            title: "First level expansion of foo!".into(),
            macro_name: "foo".into(),
            macro_kind: MacroKind::MacroCall,
            expansion: "fn generated() {}".into(),
            can_expand_further: true,
            error: None,
        })
        .unwrap(),
        json!({
            "title": "First level expansion of foo!",
            "macroName": "foo",
            "macroKind": "macroCall",
            "expansion": "fn generated() {}",
            "canExpandFurther": true,
            "error": null
        })
    );
    let prepared = json!({
        "sessionId": "7",
        "data": { "kind": "extractStructFields", "suggestedName": "Fields" }
    });
    let parsed: RefactoringPrepareResult = serde_json::from_value(prepared.clone()).unwrap();
    assert_eq!(
        parsed,
        RefactoringPrepareResult::Ready {
            session_id: "7".into(),
            data: RefactoringPrepareData::ExtractStructFields(ExtractStructFieldsData {
                suggested_name: "Fields".into(),
            }),
        }
    );
    assert_eq!(serde_json::to_value(parsed).unwrap(), prepared);
}

mod engine;
mod nested_workspaces;
mod protocol;
