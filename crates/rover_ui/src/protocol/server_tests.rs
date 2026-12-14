//! Checks the typed `rover/*` models against a real `rover-lsp`: every request is built from its
//! `Params` type and every response and notification must deserialize into the Zed-side type.
//!
//! The server comes from `ROVER_LSP_PATH` (see `script/rover-e2e`); without it the test prints
//! why and passes without doing anything.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, ChildStdin, Command, Stdio},
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    thread,
    time::{Duration, Instant},
};

use lsp::{Position, Range, TextDocumentIdentifier, TextDocumentPositionParams, Uri};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use super::*;

const TIMEOUT: Duration = Duration::from_secs(120);
const CONTENT_MODIFIED: i64 = -32801;

const CARGO_TOML: &str =
    "[package]\nname = \"rover_e2e\"\nversion = \"0.1.0\"\nedition = \"2021\"\n";
const MAIN_RS: &str = r#"mod shapes;

use shapes::Circle;

fn main() {
    let circle = Circle::new(2.0);
    let area = circle.area();
    println!("{area}");
}
"#;
const SHAPES_RS: &str = r#"pub struct Circle {
    pub radius: f64,
}

impl Circle {
    pub fn new(radius: f64) -> Circle {
        Circle { radius }
    }

    pub fn area(&self) -> f64 {
        3.14 * self.radius * self.radius
    }
}
"#;

struct Server {
    child: Child,
    stdin: ChildStdin,
    messages: Receiver<Value>,
    notifications: Vec<Value>,
    next_id: i64,
}

impl Server {
    #[allow(
        clippy::disallowed_methods,
        reason = "the test talks to the server synchronously from its own thread"
    )]
    fn start(binary: &Path, root: &Path) -> Self {
        let mut child = Command::new(binary)
            .arg("--stdio")
            .current_dir(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("starting rover-lsp");
        let stdin = child.stdin.take().unwrap();
        let mut stdout = BufReader::new(child.stdout.take().unwrap());
        let (sender, messages) = channel();
        thread::spawn(move || {
            loop {
                let mut length = None;
                loop {
                    let mut line = String::new();
                    if stdout.read_line(&mut line).unwrap_or(0) == 0 {
                        return;
                    }
                    let line = line.trim_end();
                    if line.is_empty() {
                        break;
                    }
                    if let Some(value) = line.strip_prefix("Content-Length: ") {
                        length = value.parse::<usize>().ok();
                    }
                }
                let mut body = vec![0; length.expect("a Content-Length header")];
                if stdout.read_exact(&mut body).is_err() {
                    return;
                }
                if sender.send(serde_json::from_slice(&body).unwrap()).is_err() {
                    return;
                }
            }
        });
        Self {
            child,
            stdin,
            messages,
            notifications: Vec::new(),
            next_id: 0,
        }
    }

    fn send(&mut self, message: Value) {
        let body = message.to_string();
        write!(self.stdin, "Content-Length: {}\r\n\r\n{body}", body.len()).unwrap();
        self.stdin.flush().unwrap();
    }

    fn notify(&mut self, method: &str, params: Value) {
        self.send(json!({ "jsonrpc": "2.0", "method": method, "params": params }));
    }

    /// Waits for the next message, answering the requests the server sends meanwhile.
    fn next_message(&mut self, deadline: Instant) -> Value {
        loop {
            let message = match self
                .messages
                .recv_timeout(deadline.saturating_duration_since(Instant::now()))
            {
                Ok(message) => message,
                Err(RecvTimeoutError::Timeout) => panic!("rover-lsp did not answer in time"),
                Err(RecvTimeoutError::Disconnected) => panic!("rover-lsp exited"),
            };
            match (
                message.get("id"),
                message.get("method").and_then(Value::as_str),
            ) {
                (Some(id), Some(method)) => {
                    let result = match method {
                        "workspace/configuration" => {
                            let items = message["params"]["items"].as_array().map_or(0, Vec::len);
                            Value::Array(vec![Value::Null; items])
                        }
                        "workspace/applyEdit" => json!({ "applied": false }),
                        _ => Value::Null,
                    };
                    let id = id.clone();
                    self.send(json!({ "jsonrpc": "2.0", "id": id, "result": result }));
                }
                (None, Some(_)) => {
                    self.notifications.push(message.clone());
                    return message;
                }
                _ => return message,
            }
        }
    }

    fn raw_request(&mut self, method: &str, params: Value) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            self.next_id += 1;
            let id = self.next_id;
            self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }));
            let response = loop {
                let message = self.next_message(deadline);
                if message.get("id") == Some(&json!(id)) {
                    break message;
                }
            };
            match response.get("error") {
                Some(error) if error["code"] == CONTENT_MODIFIED => continue,
                Some(error) => panic!("{method} failed: {error}"),
                None => return response.get("result").cloned().unwrap_or(Value::Null),
            }
        }
    }

    fn request<R: RoverRequest>(&mut self, params: R::Params) -> R::Result {
        let params = serde_json::to_value(params).unwrap();
        let result = self.raw_request(R::METHOD, params);
        parse(R::METHOD, result)
    }

    fn wait_for_notification(&mut self, method: &str) -> Value {
        let deadline = Instant::now() + TIMEOUT;
        if let Some(notification) = self.notifications.iter().find(|it| it["method"] == method) {
            return notification["params"].clone();
        }
        loop {
            let message = self.next_message(deadline);
            if message["method"] == method {
                return message["params"].clone();
            }
        }
    }

    fn wait_until_loaded(&mut self) {
        let deadline = Instant::now() + TIMEOUT;
        loop {
            let message = self.next_message(deadline);
            if message["method"] == "experimental/serverStatus"
                && message["params"]["quiescent"] == true
            {
                assert_eq!(message["params"]["health"], "ok", "{message}");
                return;
            }
        }
    }

    fn open(&mut self, uri: &Uri, text: &str) {
        self.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": { "uri": uri, "languageId": "rust", "version": 1, "text": text }
            }),
        );
    }

    fn shutdown(mut self) {
        self.raw_request("shutdown", Value::Null);
        self.notify("exit", Value::Null);
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            if self.child.try_wait().unwrap().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(50));
        }
        self.child.kill().ok();
    }
}

fn parse<T: DeserializeOwned>(what: &str, value: Value) -> T {
    serde_json::from_value(value.clone()).unwrap_or_else(|error| {
        panic!("the {what} payload does not match its Zed-side type: {error}\n{value:#}")
    })
}

fn position(text: &str, needle: &str, offset: u32) -> Position {
    let start = text
        .find(needle)
        .unwrap_or_else(|| panic!("{needle:?} not found"));
    let line = text[..start].matches('\n').count() as u32;
    let line_start = text[..start].rfind('\n').map_or(0, |index| index + 1);
    let character = text[line_start..start].encode_utf16().count() as u32 + offset;
    Position::new(line, character)
}

struct TempProject(PathBuf);

impl Drop for TempProject {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

#[test]
fn rover_requests_match_the_real_server() {
    let Some(binary) = std::env::var_os("ROVER_LSP_PATH").filter(|path| !path.is_empty()) else {
        eprintln!(
            "skipping the rover-lsp protocol test: ROVER_LSP_PATH is not set (run script/rover-e2e)"
        );
        return;
    };
    let unique = format!(
        "rover-ui-protocol-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    );
    let project = TempProject(std::env::temp_dir().join(unique).join("rover_e2e"));
    let root = &project.0;
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("Cargo.toml"), CARGO_TOML).unwrap();
    std::fs::write(root.join("src/main.rs"), MAIN_RS).unwrap();
    std::fs::write(root.join("src/shapes.rs"), SHAPES_RS).unwrap();
    let root_uri = Uri::from_file_path(root).unwrap();
    let main = Uri::from_file_path(root.join("src/main.rs")).unwrap();
    let shapes = Uri::from_file_path(root.join("src/shapes.rs")).unwrap();

    let mut server = Server::start(Path::new(&binary), root);
    server.raw_request(
        "initialize",
        json!({
            "processId": null,
            "rootUri": root_uri,
            "workspaceFolders": [{ "uri": root_uri, "name": "rover_e2e" }],
            "capabilities": {
                "experimental": {
                    "serverStatusNotification": true,
                    "rover": {
                        "protocolVersion": 1,
                        "customNotifications": true,
                        "interactiveRefactorings": true,
                    },
                },
            },
        }),
    );
    server.notify("initialized", json!({}));
    server.wait_until_loaded();
    server.open(&main, MAIN_RS);
    server.open(&shapes, SHAPES_RS);
    let document = |uri: &Uri| TextDocumentIdentifier::new(uri.clone());

    let changed: CargoProjectsChangedParams = parse(
        CargoProjectsChanged::METHOD,
        server.wait_for_notification(CargoProjectsChanged::METHOD),
    );
    assert_eq!(changed.project_count, 1);
    let _: LinterStatusParams = parse(
        LinterStatusChanged::METHOD,
        server.wait_for_notification(LinterStatusChanged::METHOD),
    );

    let workspace = server.request::<CargoWorkspace>(EmptyParams {});
    let [cargo_project] = workspace.projects.as_slice() else {
        panic!("expected one Cargo project: {workspace:?}");
    };
    assert_eq!(cargo_project.presentable_name, "rover_e2e");
    assert_eq!(cargo_project.status.kind, CargoProjectStatusKind::UpToDate);
    let package = cargo_project.root_package.as_ref().unwrap();
    assert_eq!(package.name, "rover_e2e");
    assert!(
        package
            .targets
            .iter()
            .any(|target| target.name == "rover_e2e" && target.kind == CargoTargetKind::Bin),
        "{package:?}"
    );

    let _ = server.request::<GetLinterStatus>(EmptyParams {});

    let expansion = server
        .request::<ExpandMacro>(ExpandMacroParams {
            text_document: document(&main),
            position: position(MAIN_RS, "println!", 2),
            recursive: true,
            step: None,
        })
        .expect("println! expands");
    assert_eq!(expansion.macro_name, "println");
    assert_eq!(expansion.macro_kind, MacroKind::MacroCall);
    assert!(!expansion.expansion.is_empty());

    let types = server.request::<ExpressionType>(ExpressionTypeParams {
        text_document: document(&main),
        position: position(MAIN_RS, "circle.area", 0),
        selection: None,
    });
    assert!(
        types
            .expressions
            .iter()
            .any(|expression| expression.text == "circle.area()" && expression.ty == "f64"),
        "{types:?}"
    );

    let _ = server.request::<GotoSuper>(TextDocumentPositionParams {
        text_document: document(&shapes),
        position: position(SHAPES_RS, "area(&self)", 1),
    });

    let surrounders = server.request::<SurroundWithList>(SurroundWithListParams {
        text_document: document(&main),
        selection: Range::new(
            position(MAIN_RS, "let area", 0),
            position(MAIN_RS, "area();", "area();".len() as u32),
        ),
    });
    assert!(!surrounders.items.is_empty());

    let preview = server.request::<ShareInPlayground>(ShareInPlaygroundParams {
        text_document: document(&main),
        selection: None,
        execute: false,
    });
    let ShareInPlaygroundResult::Preview(preview) = preview else {
        panic!("expected a preview: {preview:?}");
    };
    assert!(preview.code_preview.contains("fn main()"));

    let templates = server.request::<NewProjectTemplates>(EmptyParams {});
    assert!(!templates.templates.is_empty());

    let _ = server.request::<SsrPredefined>(EmptyParams {});

    let prepared = server.request::<RefactoringPrepare>(RefactoringPrepareParams {
        kind: RefactoringKind::ChangeSignature,
        text_document: document(&shapes),
        selection: Range::new(
            position(SHAPES_RS, "new(", 0),
            position(SHAPES_RS, "new(", 0),
        ),
        file_uris: Vec::new(),
    });
    match prepared {
        RefactoringPrepareResult::Ready {
            data: RefactoringPrepareData::ChangeSignature(data),
            ..
        } => {
            assert_eq!(data.name, "new");
            assert_eq!(data.return_type, "Circle");
            assert_eq!(data.parameters.len(), 1);
            assert_eq!(data.parameters[0].pattern, "radius");
            assert_eq!(data.parameters[0].ty, "f64");
        }
        other => panic!("expected the change signature data: {other:?}"),
    }

    server.shutdown();
}
