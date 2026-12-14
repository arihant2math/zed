//! The server with the real engine against a Cargo project on disk, through an in-memory
//! connection.

use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use parking_lot::{Mutex, MutexGuard};
use serde_json::{Value, json};

use super::TestClient;
use crate::convert;
use crate::engine::{RoverEngine, completion};
use crate::transport::{Message, error_code};

/// Loading the project and resolving the standard library take a while in debug builds.
const ENGINE_TIMEOUT: Duration = Duration::from_secs(900);

/// A server with the fixture project loaded, shared by the tests: they take turns through
/// [`session`], so the project and the standard library are only loaded once.
struct Session {
    client: TestClient,
    root: PathBuf,
    version: i32,
}

static SESSION: LazyLock<Mutex<Session>> = LazyLock::new(|| Mutex::new(Session::start()));

fn session() -> MutexGuard<'static, Session> {
    let mut session = SESSION.lock();
    session.client.pending.clear();
    while session.client.connection.receiver.try_recv().is_ok() {}
    session
}

pub(super) fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let target = to.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_dir(&entry.path(), &target);
        } else {
            std::fs::copy(entry.path(), target).unwrap();
        }
    }
}

impl Session {
    fn start() -> Session {
        let _ = tracing_subscriber::fmt()
            .with_env_filter(tracing_subscriber::EnvFilter::from_env("ROVER_LOG"))
            .with_test_writer()
            .try_init();
        // Next to the test binary rather than in a temporary directory: the shared session is
        // never dropped, and Cargo leaves a `target` directory in the project.
        let root = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join("rover-lsp-fixture");
        if root.exists() {
            std::fs::remove_dir_all(&root).unwrap();
        }
        let manifest = root
            .with_file_name(DETACHED_MANIFEST_DIR)
            .join("Cargo.toml");
        std::fs::create_dir_all(manifest.parent().unwrap()).unwrap();
        std::fs::write(&manifest, "[package]\n").unwrap();
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/fixture"),
            &root,
        );
        let root = root.canonicalize().unwrap();
        let mut client =
            TestClient::start_with_timeout(Arc::new(RoverEngine::new()), ENGINE_TIMEOUT);
        let root_uri = lsp_types::Url::from_directory_path(&root).unwrap();
        let result = client.result(
            "initialize",
            json!({
                "processId": null,
                "rootUri": root_uri,
                "capabilities": {
                    "textDocument": {
                        "definition": { "linkSupport": true },
                        "documentSymbol": { "hierarchicalDocumentSymbolSupport": true },
                        "completion": { "completionItem": { "snippetSupport": true } }
                    },
                    "experimental": { "serverStatusNotification": true }
                }
            }),
        );
        assert_eq!(result["capabilities"]["declarationProvider"], true);
        client.notify("initialized", json!({}));
        loop {
            let status = client.notification("experimental/serverStatus");
            if status["quiescent"] == true {
                assert_eq!(status["health"], "ok", "{status}");
                assert!(
                    status["message"]
                        .as_str()
                        .is_some_and(|it| it.starts_with("Loaded 1 Cargo project")),
                    "{status}"
                );
                break;
            }
        }
        let workspace = client.result("rover/cargo/workspace", json!({}));
        let project = &workspace["projects"][0];
        assert_eq!(project["status"]["kind"], "upToDate", "{project}");
        Session {
            client,
            root,
            version: 0,
        }
    }

    fn uri(&self, relative: &str) -> String {
        lsp_types::Url::from_file_path(self.root.join(relative))
            .unwrap()
            .to_string()
    }

    fn disk_text(&self, relative: &str) -> String {
        std::fs::read_to_string(self.root.join(relative)).unwrap()
    }

    /// Opens `relative` with `text`, returning its URI and version.
    fn open_text(&mut self, relative: &str, text: &str) -> (String, i32) {
        let uri = self.uri(relative);
        let version = self.open_uri(&uri, text);
        (uri, version)
    }

    fn open_uri(&mut self, uri: &str, text: &str) -> i32 {
        self.version += 1;
        self.client.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri, "languageId": "rust", "version": self.version, "text": text
                }
            }),
        );
        self.version
    }

    /// Opens `relative` with its contents on disk.
    fn open(&mut self, relative: &str) -> (String, String) {
        let text = self.disk_text(relative);
        let (uri, _) = self.open_text(relative, &text);
        (uri, text)
    }

    fn close(&mut self, uri: &str) {
        self.client.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri } }),
        );
    }

    /// The error a request fails with, retried when cancelled.
    fn error(&mut self, method: &str, params: Value) -> String {
        loop {
            let response = self.client.request(method, params.clone());
            match response.error {
                Some(error) if error.code == error_code::CONTENT_MODIFIED => continue,
                Some(error) => return error.message,
                None => panic!("`{method}` unexpectedly succeeded: {:?}", response.result),
            }
        }
    }

    /// The result of a request, retried like editors do when background work (macro
    /// expansion, indexing) cancelled it.
    fn result(&mut self, method: &str, params: Value) -> Value {
        loop {
            let response = self.client.request(method, params.clone());
            match response.error {
                Some(error) if error.code == error_code::CONTENT_MODIFIED => continue,
                Some(error) => panic!("`{method}` failed: {error:?}"),
                None => return response.result.unwrap_or(Value::Null),
            }
        }
    }
}

/// The position of the first `needle` in `text`, moved by `shift` characters.
pub(super) fn position_of(text: &str, needle: &str, shift: usize) -> Value {
    let offset = text.find(needle).unwrap_or_else(|| panic!("no `{needle}`")) + shift;
    let line = text[..offset].matches('\n').count();
    let line_start = text[..offset].rfind('\n').map_or(0, |it| it + 1);
    let character = text[line_start..offset].encode_utf16().count();
    json!({ "line": line, "character": character })
}

fn line_of(text: &str, needle: &str) -> u64 {
    position_of(text, needle, 0)["line"].as_u64().unwrap()
}

pub(super) fn at(uri: &str, text: &str, needle: &str, shift: usize) -> Value {
    json!({ "textDocument": { "uri": uri }, "position": position_of(text, needle, shift) })
}

fn document(uri: &str) -> Value {
    json!({ "textDocument": { "uri": uri } })
}

/// The text covered by an LSP range.
fn text_at(text: &str, range: &Value) -> String {
    let line_index = rover_base::text::LineIndex::new(text);
    let range: lsp_types::Range = serde_json::from_value(range.clone()).unwrap();
    let range = convert::text_range(&line_index, range).unwrap();
    text[range].to_owned()
}

/// Applies LSP text edits to `text`.
fn apply_edits(text: &str, edits: &Value) -> String {
    let line_index = rover_base::text::LineIndex::new(text);
    let mut edits: Vec<(rover_base::text::TextRange, String)> = edits
        .as_array()
        .unwrap()
        .iter()
        .map(|edit| {
            let range: lsp_types::Range = serde_json::from_value(edit["range"].clone()).unwrap();
            (
                convert::text_range(&line_index, range).unwrap(),
                edit["newText"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    edits.sort_by_key(|(range, _)| std::cmp::Reverse(range.start()));
    let mut text = text.to_owned();
    for (range, new_text) in edits {
        text.replace_range(std::ops::Range::<usize>::from(range), &new_text);
    }
    text
}

fn messages(diagnostics: &Value) -> Vec<String> {
    diagnostics
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["message"].as_str().unwrap().to_owned())
        .collect()
}

pub(super) fn find<'a>(items: &'a Value, key: &str, value: &str) -> &'a Value {
    items
        .as_array()
        .unwrap_or_else(|| panic!("not an array: {items}"))
        .iter()
        .find(|item| item[key] == value)
        .unwrap_or_else(|| panic!("no item with {key} = {value} in {items}"))
}

const PLAYGROUND: &str = "src/playground.rs";

/// A manifest outside of the fixture project, so editing it does not reload the project.
const DETACHED_MANIFEST_DIR: &str = "rover-lsp-detached-manifest";

#[test]
fn publishes_diagnostics_and_updates_them_on_incremental_changes() {
    let mut session = session();
    let text = "fn broken( {}\n\nfn check() -> i32 {\n    let x = 1;\n    x = 2;\n    let s: i32 = \"text\";\n    let unused = 5;\n    s\n}\n";
    let (uri, version) = session.open_text(PLAYGROUND, text);
    let diagnostics = session.client.diagnostics(&uri, version);
    let syntax_error = find(
        &diagnostics,
        "message",
        "')' or <self parameter> expected, got '{'",
    );
    assert_eq!(syntax_error["severity"], 1);
    assert_eq!(
        syntax_error["range"]["start"],
        json!({ "line": 0, "character": 10 })
    );
    let reassignment = find(
        &diagnostics,
        "message",
        "Cannot assign twice to immutable variable",
    );
    assert_eq!(reassignment["code"], "E0384");
    assert_eq!(text_at(text, &reassignment["range"]), "x = 2");
    let mismatch = find(&diagnostics, "code", "E0308");
    assert_eq!(
        mismatch["message"],
        "mismatched types\nexpected `i32`, found `&str`"
    );
    assert_eq!(text_at(text, &mismatch["range"]), "\"text\"");
    let unused = find(&diagnostics, "message", "Variable `unused` is never used");
    assert_eq!(unused["severity"], 2);
    assert_eq!(unused["tags"], json!([1]));

    session.client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": version + 1 },
            "contentChanges": [
                { "range": { "start": { "line": 0, "character": 10 }, "end": { "line": 0, "character": 10 } }, "text": ")" },
                { "range": { "start": { "line": 3, "character": 8 }, "end": { "line": 3, "character": 8 } }, "text": "mut " }
            ]
        }),
    );
    let diagnostics = session.client.diagnostics(&uri, version + 1);
    let messages = messages(&diagnostics);
    assert!(
        !messages.iter().any(|it| it.contains("expected, got")),
        "{messages:?}"
    );
    assert!(
        !messages.iter().any(|it| it.contains("Cannot assign twice")),
        "{messages:?}"
    );
    assert!(
        messages.iter().any(|it| it.contains("mismatched types")),
        "{messages:?}"
    );
    session.close(&uri);
}

#[test]
fn reports_no_errors_in_cfg_disabled_code() {
    let mut session = session();
    let text = r#"pub fn value() -> u8 {
    #[cfg(feature = "tls-openssl")]
    {
        openssl_only()
    }
    #[cfg(not(feature = "tls-openssl"))]
    {
        missing_when_enabled()
    }
}

#[cfg(feature = "tls-openssl")]
fn gated() -> u8 {
    let s: i32 = "text";
    undefined_in_gated()
}

pub struct Config {
    #[cfg(feature = "tls-openssl")]
    pub openssl: u8,
    pub port: u16,
}

pub fn config() -> Config {
    Config {
        #[cfg(feature = "tls-openssl")]
        openssl: 1,
        port: 80,
    }
}

/// ```
/// let n: u32 = "1".parse()?;
/// assert_eq!(n, 1);
/// # Ok::<(), Box<dyn std::error::Error>>(())
/// ```
pub fn parses() {}

/// ```
/// let s = undefined_in_doctest_of_gated();
/// ```
#[cfg(feature = "tls-openssl")]
pub fn gated_doc() {}

/// ```
/// # #[cfg(unix)] {
/// let s = String::new();
/// assert!(s.is_empty());
/// # }
/// ```
pub fn unix_doc() {}

macro_rules! cfg_openssl {
    ($($item:item)*) => { $( #[cfg(feature = "tls-openssl")] $item )* };
}

cfg_openssl! {
    /// ```
    /// let s = undefined_in_doctest_of_macro_gated();
    /// ```
    pub fn macro_gated_doc() {}
}

macro_rules! items {
    ($($item:item)*) => { $( $item )* };
}

items! {
    /// ```
    /// let s = missing_in_doctest_of_macro_item();
    /// ```
    pub fn macro_doc() {}
}
"#;
    let (uri, version) = session.open_text(PLAYGROUND, text);
    let errors: Vec<String> = session
        .client
        .diagnostics(&uri, version)
        .as_array()
        .unwrap()
        .iter()
        .filter(|it| it["severity"] == 1)
        .map(|it| it["message"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(
        errors,
        [
            "Unresolved reference: `missing_when_enabled`",
            "Unresolved reference: `missing_in_doctest_of_macro_item`"
        ],
        "{errors:?}"
    );
    session.close(&uri);
}

#[test]
fn reports_no_errors_in_files_of_cfg_disabled_modules() {
    let mut session = session();
    let gated_text = r#"use std::fmt;

pub struct Lagged(pub u64);

impl fmt::Display for Lagged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl fmt::Debug for Lagged {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for Lagged {}

pub fn broken() -> u8 {
    undefined_in_disabled_file()
}
"#;
    std::fs::write(session.root.join("src/cfg_gated.rs"), gated_text).unwrap();
    let lib =
        session.disk_text("src/lib.rs") + "\n#[cfg(feature = \"tls-openssl\")]\nmod cfg_gated;\n";
    let (lib_uri, _) = session.open_text("src/lib.rs", &lib);
    let (uri, version) = session.open_text("src/cfg_gated.rs", gated_text);
    let diagnostics = session.client.diagnostics(&uri, version);
    let errors: Vec<&Value> = diagnostics
        .as_array()
        .unwrap()
        .iter()
        .filter(|it| it["severity"] == 1)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    session.close(&uri);
    session.close(&lib_uri);
    std::fs::remove_file(session.root.join("src/cfg_gated.rs")).unwrap();
}

#[test]
fn crate_visible_items_of_files_in_several_crates_are_visible_in_all_of_them() {
    let mut session = session();
    let shared_text = "pub(crate) fn helper() -> u8 {\n    1\n}\n";
    std::fs::write(session.root.join("src/shared.rs"), shared_text).unwrap();
    let lib = session.disk_text("src/lib.rs") + "\nmod shared;\n";
    let (lib_uri, _) = session.open_text("src/lib.rs", &lib);
    let (shared_uri, _) = session.open_text("src/shared.rs", shared_text);
    let main = session.disk_text("src/main.rs")
        + "\nmod shared;\n\nfn use_shared() -> u8 {\n    shared::helper()\n}\n";
    let (uri, version) = session.open_text("src/main.rs", &main);
    let diagnostics = session.client.diagnostics(&uri, version);
    let errors: Vec<&Value> = diagnostics
        .as_array()
        .unwrap()
        .iter()
        .filter(|it| it["severity"] == 1)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    session.close(&uri);
    session.close(&shared_uri);
    session.close(&lib_uri);
    std::fs::remove_file(session.root.join("src/shared.rs")).unwrap();
}

#[test]
fn navigates_to_definitions_declarations_types_and_implementations() {
    let mut session = session();
    let (main_uri, main) = session.open("src/main.rs");
    let shapes_uri = session.uri("src/shapes.rs");
    let shapes = session.disk_text("src/shapes.rs");

    let definition = session.result(
        "textDocument/definition",
        at(&main_uri, &main, "Circle::new", 9),
    );
    let target = &definition[0];
    assert_eq!(target["targetUri"], shapes_uri);
    assert_eq!(
        target["targetSelectionRange"]["start"],
        position_of(&shapes, "new(radius", 0)
    );

    let definition = session.result("textDocument/definition", at(&main_uri, &main, "area()", 1));
    assert_eq!(
        definition[0]["targetRange"]["start"]["line"],
        line_of(&shapes, "fn area(&self) -> f64 {\n        3.0")
    );
    let declaration = session.result(
        "textDocument/declaration",
        at(&main_uri, &main, "area()", 1),
    );
    assert_eq!(
        declaration[0]["targetSelectionRange"]["start"],
        position_of(&shapes, "area(&self) -> f64;", 0)
    );

    let type_definition = session.result(
        "textDocument/typeDefinition",
        at(&main_uri, &main, "circle.area", 1),
    );
    assert_eq!(
        type_definition[0]["targetSelectionRange"]["start"],
        position_of(&shapes, "Circle {\n    pub radius", 0)
    );

    let implementations = session.result(
        "textDocument/implementation",
        at(&shapes_uri, &shapes, "trait Shape", 7),
    );
    let mut lines: Vec<u64> = implementations
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["targetRange"]["start"]["line"].as_u64().unwrap())
        .collect();
    lines.sort_unstable();
    assert_eq!(
        lines,
        [
            line_of(&shapes, "impl Shape for Circle"),
            line_of(&shapes, "impl Shape for Square")
        ]
    );

    let parent = session.result(
        "experimental/parentModule",
        at(&shapes_uri, &shapes, "pub struct Square", 0),
    );
    let lib = session.disk_text("src/lib.rs");
    assert_eq!(parent[0]["targetUri"], session.uri("src/lib.rs"));
    assert_eq!(
        parent[0]["targetRange"]["start"]["line"],
        line_of(&lib, "pub mod shapes;")
    );
    session.close(&main_uri);
}

#[test]
fn shows_incoming_and_outgoing_calls_through_traits() {
    let mut session = session();
    let (main_uri, main) = session.open("src/main.rs");
    let shapes_uri = session.uri("src/shapes.rs");
    let shapes = session.disk_text("src/shapes.rs");
    let lib_uri = session.uri("src/lib.rs");
    let lib = session.disk_text("src/lib.rs");

    let items = session.result(
        "textDocument/prepareCallHierarchy",
        at(&shapes_uri, &shapes, "area(&self) -> f64 {\n        3.0", 0),
    );
    let circle_area = &items[0];
    assert_eq!(circle_area["name"], "area");
    assert_eq!(circle_area["uri"], shapes_uri);

    let at_call = session.result(
        "textDocument/prepareCallHierarchy",
        at(&main_uri, &main, "area()", 0),
    );
    assert_eq!(at_call[0]["selectionRange"], circle_area["selectionRange"]);

    let incoming = session.result(
        "callHierarchy/incomingCalls",
        json!({ "item": circle_area }),
    );
    let main_call = incoming
        .as_array()
        .unwrap()
        .iter()
        .find(|call| call["from"]["name"] == "main")
        .unwrap_or_else(|| panic!("no call from `main` in {incoming}"));
    assert_eq!(main_call["from"]["uri"], main_uri);
    assert_eq!(main_call["from"]["data"], Value::Null);
    assert_eq!(text_at(&main, &main_call["fromRanges"][0]), "area");
    let dyn_call = incoming
        .as_array()
        .unwrap()
        .iter()
        .find(|call| call["from"]["name"] == "total_area")
        .unwrap_or_else(|| panic!("no call from `total_area` in {incoming}"));
    assert_eq!(dyn_call["from"]["uri"], lib_uri);
    assert_eq!(dyn_call["from"]["data"]["dispatch"], "trait");
    assert!(
        dyn_call["from"]["detail"]
            .as_str()
            .is_some_and(|detail| detail.contains("via trait `Shape::area`")),
        "{dyn_call}"
    );
    assert_eq!(text_at(&lib, &dyn_call["fromRanges"][0]), "area");

    let main_item = session.result(
        "textDocument/prepareCallHierarchy",
        at(&main_uri, &main, "fn main", 3),
    );
    let outgoing = session.result(
        "callHierarchy/outgoingCalls",
        json!({ "item": main_item[0] }),
    );
    let callees: Vec<&str> = outgoing
        .as_array()
        .unwrap()
        .iter()
        .map(|call| call["to"]["name"].as_str().unwrap())
        .collect();
    assert_eq!(callees, ["new", "add", "area"]);
    assert_eq!(text_at(&main, &outgoing[2]["fromRanges"][0]), "area");
    assert_eq!(outgoing[2]["to"]["uri"], shapes_uri);
    session.close(&main_uri);
}

#[test]
fn finds_references_and_highlights_occurrences() {
    let mut session = session();
    let (main_uri, main) = session.open("src/main.rs");
    let lib_uri = session.uri("src/lib.rs");
    let lib = session.disk_text("src/lib.rs");

    let references = |session: &mut Session, include_declaration: bool| {
        let mut params = at(&lib_uri, &lib, "fn add", 4);
        params["context"] = json!({ "includeDeclaration": include_declaration });
        let mut locations: Vec<(String, u64)> = session
            .result("textDocument/references", params)
            .as_array()
            .unwrap()
            .iter()
            .map(|it| {
                (
                    it["uri"].as_str().unwrap().to_owned(),
                    it["range"]["start"]["line"].as_u64().unwrap(),
                )
            })
            .collect();
        locations.sort();
        locations
    };
    let mut expected = vec![
        (lib_uri.clone(), line_of(&lib, "assert_eq!(add")),
        (main_uri.clone(), line_of(&main, "use fixture")),
        (main_uri.clone(), line_of(&main, "let sum")),
    ];
    expected.sort();
    assert_eq!(references(&mut session, false), expected);
    expected.push((lib_uri.clone(), line_of(&lib, "pub fn add")));
    expected.sort();
    assert_eq!(references(&mut session, true), expected);

    let mut params = at(&lib_uri, &lib, "fn add", 4);
    params["context"] = json!({ "includeDeclaration": false });
    let mut usages: Vec<(u64, bool, Value)> = session
        .result("rover/findUsages", params)
        .as_array()
        .unwrap()
        .iter()
        .map(|it| {
            (
                it["location"]["range"]["start"]["line"].as_u64().unwrap(),
                it["isTest"].as_bool().unwrap(),
                it["usageType"].clone(),
            )
        })
        .collect();
    usages.sort_by_key(|it| it.0);
    assert!(
        usages.contains(&(
            line_of(&lib, "assert_eq!(add"),
            true,
            json!("function call")
        )),
        "{usages:?}"
    );
    assert!(
        usages.contains(&(line_of(&main, "let sum"), false, json!("function call"))),
        "{usages:?}"
    );

    let highlights = session.result(
        "textDocument/documentHighlight",
        at(&main_uri, &main, "circle =", 1),
    );
    let highlights: Vec<(String, u64)> = highlights
        .as_array()
        .unwrap()
        .iter()
        .map(|it| (text_at(&main, &it["range"]), it["kind"].as_u64().unwrap()))
        .collect();
    assert_eq!(
        highlights,
        [("circle".to_owned(), 3), ("circle".to_owned(), 2)]
    );
    session.close(&main_uri);
}

#[test]
fn shows_documentation_and_signatures() {
    let mut session = session();
    let (main_uri, main) = session.open("src/main.rs");
    let hover = session.result("textDocument/hover", at(&main_uri, &main, "add(1", 1));
    let markdown = hover["contents"]["value"].as_str().unwrap();
    assert!(
        markdown.contains("```rust\nfixture\npub fn add(left: i32, right: i32) -> i32\n```"),
        "{markdown}"
    );
    assert!(
        markdown.ends_with("Adds two numbers.\n\nReturns their sum."),
        "{markdown}"
    );
    assert_eq!(text_at(&main, &hover["range"]), "add");

    let help = session.result(
        "textDocument/signatureHelp",
        at(&main_uri, &main, "add(1, 2)", 7),
    );
    assert_eq!(help["signatures"][0]["label"], "left: i32, right: i32");
    assert_eq!(help["activeParameter"], 1);

    let docs = session.result(
        "experimental/externalDocs",
        at(&main_uri, &main, "println", 1),
    );
    assert_eq!(
        docs["web"],
        "https://doc.rust-lang.org/std/macro.println.html"
    );
    session.close(&main_uri);
}

#[test]
fn lists_document_and_workspace_symbols() {
    let mut session = session();
    let (uri, _) = session.open("src/shapes.rs");
    let symbols = session.result("textDocument/documentSymbol", document(&uri));
    let names: Vec<&str> = symbols
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["name"].as_str().unwrap())
        .collect();
    for name in ["Shape", "Circle", "Square"] {
        assert!(names.contains(&name), "{names:?}");
    }
    let shape = find(&symbols, "name", "Shape");
    assert_eq!(shape["kind"], 11);
    let methods: Vec<&str> = shape["children"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["name"].as_str().unwrap())
        .collect();
    assert_eq!(methods, ["area() -> f64", "name() -> String"]);

    let symbols = session.result("workspace/symbol", json!({ "query": "Squ" }));
    let square = find(&symbols, "name", "Square");
    assert_eq!(square["location"]["uri"], uri);
    assert_eq!(square["kind"], 23);
    session.close(&uri);
}

#[test]
fn completes_members_and_imports_out_of_scope_items() {
    let mut session = session();
    let text = "use crate::shapes::Circle;\n\nfn check(c: Circle) -> f64 {\n    c.ar\n}\n\nfn make() {\n    Squ\n}\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);

    let completion = session.result("textDocument/completion", at(&uri, text, "c.ar", 4));
    let items = &completion["items"];
    let area = find(items, "label", "area");
    assert_eq!(area["kind"], 2);
    assert_eq!(area["detail"], "f64");
    assert_eq!(text_at(text, &area["textEdit"]["range"]), "ar");
    let resolved = session.result("completionItem/resolve", area.clone());
    assert_eq!(resolved["textEdit"]["newText"], "area()");
    assert_eq!(
        resolved["additionalTextEdits"],
        json!([{
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
            "newText": "use crate::Shape;\n"
        }])
    );
    assert!(
        resolved["documentation"]["value"]
            .as_str()
            .unwrap()
            .contains("fn area(&self) -> f64")
    );

    let completion = session.result("textDocument/completion", at(&uri, text, "Squ\n", 3));
    let square = find(&completion["items"], "label", "Square");
    let resolved = session.result("completionItem/resolve", square.clone());
    assert_eq!(resolved["textEdit"]["newText"], "Square");
    let imported = apply_edits(text, &resolved["additionalTextEdits"]);
    assert!(
        imported.starts_with("use crate::shapes::Circle;\nuse crate::Square;\n"),
        "{imported}"
    );
    session.close(&uri);
}

#[test]
fn completes_out_of_scope_items_once_a_prefix_is_typed() {
    let mut session = session();
    let text = "fn make() -> f64 {\n    let square_side = 2.0;\n    \n}\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);

    let completion = session.result("textDocument/completion", at(&uri, text, "    \n}", 4));
    assert_eq!(completion["isIncomplete"], true);
    let items = completion["items"].as_array().unwrap();
    assert!(items.len() <= completion::MAX_ITEMS, "{}", items.len());
    assert!(items.iter().any(|item| item["label"] == "square_side"));
    assert!(items.iter().all(|item| item["label"] != "Square"));

    let text = "fn make() -> f64 {\n    let square_side = 2.0;\n    Sq\n}\n";
    session.close(&uri);
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let completion = session.result("textDocument/completion", at(&uri, text, "Sq\n", 2));
    let labels: Vec<&str> = completion["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|item| item["label"].as_str().unwrap())
        .collect();
    let rank = |label| labels.iter().position(|it| *it == label);
    assert!(rank("Square").is_some(), "{labels:?}");
    assert!(rank("square_side") < rank("Square"), "{labels:?}");
    session.close(&uri);
}

#[test]
fn semantic_tokens_delta_edits_previous_tokens() {
    let mut session = session();
    let (uri, version) = session.open_text("src/delta.rs", "fn first() {}\n");
    let full = session.result("textDocument/semanticTokens/full", document(&uri));
    let decode = |data: &Value| -> Vec<u64> {
        data.as_array()
            .unwrap()
            .iter()
            .map(|it| it.as_u64().unwrap())
            .collect()
    };
    let mut data = decode(&full["data"]);
    let unchanged = session.result(
        "textDocument/semanticTokens/full/delta",
        json!({ "textDocument": { "uri": uri }, "previousResultId": full["resultId"] }),
    );
    assert_eq!(unchanged["edits"], json!([]), "{unchanged}");

    session.client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": uri, "version": version + 1 },
            "contentChanges": [{ "text": "fn first() {}\nfn second() { first(); }\n" }]
        }),
    );
    let delta = session.result(
        "textDocument/semanticTokens/full/delta",
        json!({ "textDocument": { "uri": uri }, "previousResultId": unchanged["resultId"] }),
    );
    for edit in delta["edits"].as_array().unwrap() {
        let start = edit["start"].as_u64().unwrap() as usize;
        let deleted = edit["deleteCount"].as_u64().unwrap() as usize;
        data.splice(start..start + deleted, decode(&edit["data"]));
    }
    let full = session.result("textDocument/semanticTokens/full", document(&uri));
    assert_eq!(data, decode(&full["data"]));
    assert!(data.len() > 10, "{data:?}");

    let stale = session.result(
        "textDocument/semanticTokens/full/delta",
        json!({ "textDocument": { "uri": uri }, "previousResultId": "stale" }),
    );
    assert_eq!(decode(&stale["data"]), data);
    session.close(&uri);
}

#[test]
fn highlights_folds_and_extends_selections() {
    let mut session = session();
    let (main_uri, main) = session.open("src/main.rs");
    let legend = convert::semantic_tokens_legend();
    let tokens = session.result("textDocument/semanticTokens/full", document(&main_uri));
    let data: Vec<u64> = tokens["data"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it.as_u64().unwrap())
        .collect();
    let (mut line, mut character) = (0, 0);
    let mut decoded = Vec::new();
    for token in data.chunks(5) {
        if token[0] > 0 {
            character = 0;
        }
        line += token[0];
        character += token[1];
        decoded.push((
            line,
            character,
            token[2],
            legend.token_types[token[3] as usize].as_str().to_owned(),
        ));
    }
    let token_at = |needle: &str, shift: usize| {
        let position = position_of(&main, needle, shift);
        decoded
            .iter()
            .find(|(line, character, _, _)| {
                *line == position["line"] && *character == position["character"]
            })
            .map(|(_, _, _, kind)| kind.clone())
            .unwrap_or_else(|| panic!("no token at `{needle}`: {decoded:?}"))
    };
    assert_eq!(token_at("fn main", 0), "keyword");
    assert_eq!(token_at("add(1", 0), "function");
    assert_eq!(token_at("2.0", 0), "number");
    assert_eq!(token_at("main()", 0), "function");

    let shapes_uri = session.uri("src/shapes.rs");
    let shapes = session.disk_text("src/shapes.rs");
    let folding = session.result("textDocument/foldingRange", document(&shapes_uri));
    let impl_line = line_of(&shapes, "impl Circle {");
    assert!(
        folding
            .as_array()
            .unwrap()
            .iter()
            .any(|it| it["startLine"] == impl_line && it["endLine"] == impl_line + 4),
        "{folding}"
    );

    let selection = session.result(
        "textDocument/selectionRange",
        json!({ "textDocument": { "uri": main_uri }, "positions": [position_of(&main, "2.0", 1)] }),
    );
    let mut ranges = Vec::new();
    let mut current = &selection[0];
    while !current.is_null() {
        ranges.push(text_at(&main, &current["range"]));
        current = &current["parent"];
    }
    assert_eq!(ranges[0], "2.0");
    assert!(
        ranges.contains(&"Circle::new(2.0)".to_owned()),
        "{ranges:?}"
    );
    assert!(ranges.windows(2).all(|pair| pair[1].len() > pair[0].len()));
    assert_eq!(ranges.last().unwrap(), &main);
    session.close(&main_uri);
}

#[test]
fn shows_type_and_parameter_inlay_hints() {
    let mut session = session();
    let (uri, main) = session.open("src/main.rs");
    let hints = session.result(
        "textDocument/inlayHint",
        json!({
            "textDocument": { "uri": uri },
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 10, "character": 0 } }
        }),
    );
    let rendered: Vec<(Value, String, (bool, bool))> = hints
        .as_array()
        .unwrap()
        .iter()
        .map(|hint| {
            let label = match &hint["label"] {
                Value::String(label) => label.clone(),
                parts => parts
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|part| part["value"].as_str().unwrap())
                    .collect(),
            };
            let padding = (
                hint["paddingLeft"].as_bool().unwrap(),
                hint["paddingRight"].as_bool().unwrap(),
            );
            (hint["position"].clone(), label, padding)
        })
        .collect();
    for expected in [
        (
            position_of(&main, "circle =", 6),
            ": Circle",
            (false, false),
        ),
        (position_of(&main, "2.0", 0), "radius:", (false, true)),
        (position_of(&main, "sum =", 3), ": i32", (false, false)),
        (position_of(&main, "1, 2", 0), "left:", (false, true)),
        (position_of(&main, "2)", 0), "right:", (false, true)),
    ] {
        assert!(
            rendered.contains(&(expected.0.clone(), expected.1.to_owned(), expected.2)),
            "missing {expected:?} in {rendered:?}"
        );
    }
    session.close(&uri);
}

#[test]
fn offers_and_applies_quick_fixes_and_intentions() {
    let mut session = session();
    let text = "fn check() -> i32 {\n    let x = 1;\n    x = 2;\n    let sum = crate::add(x, 2);\n    sum\n}\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let range =
        json!({ "start": position_of(text, "x = 2", 0), "end": position_of(text, "x = 2", 0) });
    let actions = session.result(
        "textDocument/codeAction",
        json!({ "textDocument": { "uri": uri }, "range": range, "context": { "diagnostics": [] } }),
    );
    let fix = find(&actions, "title", "Make `x` mutable");
    assert_eq!(fix["kind"], "quickfix");
    assert_eq!(fix["diagnostics"][0]["code"], "E0384");
    let resolved = session.result("codeAction/resolve", fix.clone());
    let change = &resolved["edit"]["documentChanges"][0];
    assert_eq!(change["textDocument"]["uri"], uri);
    let fixed = apply_edits(text, &change["edits"]);
    assert!(
        fixed.contains("let mut  x = 1;") || fixed.contains("let mut x = 1;"),
        "{fixed}"
    );

    let range =
        json!({ "start": position_of(text, "sum =", 1), "end": position_of(text, "sum =", 1) });
    let actions = session.result(
        "textDocument/codeAction",
        json!({
            "textDocument": { "uri": uri },
            "range": range,
            "context": { "diagnostics": [], "only": ["refactor"] }
        }),
    );
    assert!(
        actions
            .as_array()
            .unwrap()
            .iter()
            .all(|it| it["kind"] == "refactor.rewrite")
    );
    let intention = find(&actions, "title", "Specify type explicitly");
    let resolved = session.result("codeAction/resolve", intention.clone());
    let edited = apply_edits(text, &resolved["edit"]["documentChanges"][0]["edits"]);
    assert!(
        edited.contains("let sum:i32 =") || edited.contains("let sum: i32 ="),
        "{edited}"
    );

    let diagnostics_after = session.result("textDocument/hover", at(&uri, text, "x = 2", 0));
    assert!(
        diagnostics_after.is_object(),
        "the sandbox restored the document"
    );
    session.close(&uri);
}

#[test]
fn renames_across_files_and_refuses_library_items() {
    let mut session = session();
    let (main_uri, main) = session.open("src/main.rs");
    let prepared = session.result(
        "textDocument/prepareRename",
        at(&main_uri, &main, "Circle::", 2),
    );
    assert_eq!(text_at(&main, &prepared), "Circle");

    let mut params = at(&main_uri, &main, "Circle::", 2);
    params["newName"] = json!("Disk");
    let edit = session.result("textDocument/rename", params);
    let mut renamed: Vec<(String, usize)> = edit["documentChanges"]
        .as_array()
        .unwrap()
        .iter()
        .map(|change| {
            let edits = change["edits"].as_array().unwrap();
            assert!(edits.iter().all(|it| it["newText"] == "Disk"), "{change}");
            let uri = change["textDocument"]["uri"].as_str().unwrap();
            (uri.rsplit('/').next().unwrap().to_owned(), edits.len())
        })
        .collect();
    renamed.sort();
    assert_eq!(
        renamed,
        [
            ("lib.rs".to_owned(), 1),
            ("main.rs".to_owned(), 2),
            ("shapes.rs".to_owned(), 5)
        ]
    );

    let error = session.error(
        "textDocument/prepareRename",
        at(&main_uri, &main, "println", 1),
    );
    assert_eq!(error, "Elements of libraries cannot be renamed");
    let mut params = at(&main_uri, &main, "circle =", 1);
    params["newName"] = json!("not valid");
    let error = session.error("textDocument/rename", params);
    assert_eq!(error, "`not valid` is not a valid identifier");
    session.close(&main_uri);
}

#[test]
fn resolves_renames_and_uses_identifiers_captured_by_format_strings() {
    let mut session = session();
    let text = "use std::fmt::Write;\n\nconst LIMIT: usize = 3;\n\nfn check(count: usize, out: &mut String) {\n    if count == LIMIT { panic!(\"count: {count:?} of {LIMIT}\"); }\n    let _ = write!(out, \"{count:>5}\");\n}\n";
    let (uri, version) = session.open_text(PLAYGROUND, text);
    let messages = messages(&session.client.diagnostics(&uri, version));
    assert!(
        !messages
            .iter()
            .any(|it| it.contains("never used") || it.contains("Unused")),
        "{messages:?}"
    );

    let definition = session.result("textDocument/definition", at(&uri, text, "{count:?}", 1));
    assert_eq!(
        definition[0]["targetSelectionRange"]["start"],
        position_of(text, "count: usize", 0)
    );
    let definition = session.result("textDocument/definition", at(&uri, text, "{LIMIT}", 2));
    assert_eq!(
        definition[0]["targetSelectionRange"]["start"],
        position_of(text, "LIMIT: usize", 0)
    );

    let mut params = at(&uri, text, "count: usize", 0);
    params["context"] = json!({ "includeDeclaration": false });
    let references: Vec<Value> = session
        .result("textDocument/references", params)
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["range"]["start"].clone())
        .collect();
    assert_eq!(
        references,
        [
            position_of(text, "count ==", 0),
            position_of(text, "{count:?}", 1),
            position_of(text, "{count:>5}", 1),
        ]
    );

    let prepared = session.result("textDocument/prepareRename", at(&uri, text, "{count:?}", 3));
    assert_eq!(text_at(text, &prepared), "count");
    let mut params = at(&uri, text, "{count:?}", 3);
    params["newName"] = json!("total");
    let edit = session.result("textDocument/rename", params);
    let edits = &edit["documentChanges"][0]["edits"];
    assert_eq!(
        apply_edits(text, edits),
        text.replace("count: usize", "total: usize")
            .replace("count ==", "total ==")
            .replace("{count", "{total")
    );
    session.close(&uri);
}

#[test]
fn formats_documents_with_rustfmt() {
    let mut session = session();
    let text = "fn  check( )->i32{\n1+  2}\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let edits = session.result(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": uri }, "options": { "tabSize": 4, "insertSpaces": true } }),
    );
    assert_eq!(
        apply_edits(text, &edits),
        "fn check() -> i32 {\n    1 + 2\n}\n"
    );
    session.close(&uri);
}

#[allow(
    clippy::disallowed_methods,
    reason = "a quick probe of the test environment"
)]
fn rustfmt_is_installed() -> bool {
    std::process::Command::new("rustfmt")
        .arg("--version")
        .output()
        .is_ok_and(|output| output.status.success())
}

#[test]
fn formats_whole_documents_with_rustfmt_and_ranges_with_the_built_in_formatter() {
    if !rustfmt_is_installed() {
        return;
    }
    let mut session = session();
    let text = "use std::fmt;\nuse std::collections::HashMap;\n\nfn check( )->i32{\n    let x: Unknown = missing( 1 );\n1+  2}\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let edits = session.result(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": uri }, "options": { "tabSize": 4, "insertSpaces": true } }),
    );
    assert_eq!(
        apply_edits(text, &edits),
        "use std::collections::HashMap;\nuse std::fmt;\n\nfn check() -> i32 {\n    let x: Unknown = missing(1);\n    1 + 2\n}\n",
        "rustfmt sorts the imports and doesn't mind unresolved names"
    );

    let end = position_of(text, "2}", 0);
    let edits = session.result(
        "textDocument/rangeFormatting",
        json!({
            "textDocument": { "uri": uri },
            "range": { "start": { "line": 0, "character": 0 }, "end": end },
            "options": { "tabSize": 4, "insertSpaces": true }
        }),
    );
    let formatted = apply_edits(text, &edits);
    assert!(
        formatted.starts_with("use std::fmt;\nuse std::collections::HashMap;\n"),
        "{formatted}"
    );
    assert!(formatted.contains("fn check() -> i32 {"), "{formatted}");
    session.close(&uri);
}

#[test]
fn keeps_documents_rustfmt_fails_to_format() {
    if !rustfmt_is_installed() {
        return;
    }
    let mut session = session();
    let text = "fn  check( )->i32{\n1+  2}\nfn broken( {\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let edits = session.result(
        "textDocument/formatting",
        json!({ "textDocument": { "uri": uri }, "options": { "tabSize": 4, "insertSpaces": true } }),
    );
    assert!(
        edits.is_null() || apply_edits(text, &edits) == text,
        "{edits}"
    );
    session.close(&uri);
}

#[test]
fn range_formatting_keeps_rustfmt_skip_items() {
    let mut session = session();
    let text = "#[rustfmt::skip]\nconst MATRIX: [i32; 4] = [\n    1, 0,\n    0, 1,\n];\nconst  OTHER:i32=1;\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let edits = session.result(
        "textDocument/rangeFormatting",
        json!({
            "textDocument": { "uri": uri },
            "range": {
                "start": { "line": 0, "character": 0 },
                "end": position_of(text, "=1;", 3)
            },
            "options": { "tabSize": 4, "insertSpaces": true }
        }),
    );
    assert_eq!(
        apply_edits(text, &edits),
        "#[rustfmt::skip]\nconst MATRIX: [i32; 4] = [\n    1, 0,\n    0, 1,\n];\nconst OTHER: i32 = 1;\n"
    );
    session.close(&uri);
}

#[test]
fn runs_tests_with_nextest() {
    let mut session = session();
    let (lib_uri, _) = session.open("src/lib.rs");
    let runnables = session.result(
        "experimental/runnables",
        json!({ "textDocument": { "uri": lib_uri }, "testRunner": "nextest" }),
    );
    let test = find(&runnables, "label", "Test tests::adds_numbers");
    assert_eq!(
        test["args"]["cargoArgs"],
        json!([
            "nextest",
            "run",
            "--package",
            "fixture",
            "--lib",
            "-E",
            "test(=tests::adds_numbers)"
        ])
    );
    assert_eq!(test["args"]["executableArgs"], json!([]));
    let module = find(&runnables, "label", "Test lib::tests");
    assert_eq!(
        module["args"]["cargoArgs"],
        json!([
            "nextest",
            "run",
            "--package",
            "fixture",
            "--lib",
            "-E",
            "test(~tests)"
        ])
    );

    let output = [
        r#"{"type":"suite","event":"started","test_count":1,"nextest":{"crate":"fixture","test_binary":"fixture","kind":"lib"}}"#,
        r#"{"type":"test","event":"started","name":"fixture::fixture$tests::adds_numbers"}"#,
        r#"{"type":"test","event":"failed","name":"fixture::fixture$tests::adds_numbers","exec_time":0.01,"stdout":"thread 'tests::adds_numbers' panicked at src/lib.rs:25:9:\nboom\n"}"#,
    ]
    .join("\n");
    let rerun = session.result(
        "rover/nextest/rerunFailed",
        json!({ "runnable": module["args"], "output": output }),
    );
    assert_eq!(rerun["label"], "Rerun tests::adds_numbers");
    assert_eq!(
        rerun["args"]["cargoArgs"],
        json!([
            "nextest",
            "run",
            "--package",
            "fixture",
            "--lib",
            "--no-fail-fast",
            "--run-ignored",
            "all",
            "-E",
            "binary_id(=fixture) & test(=tests::adds_numbers)"
        ])
    );
    assert_eq!(rerun["args"]["cwd"], module["args"]["cwd"]);
}

#[test]
fn provides_runnables_and_code_lenses() {
    let mut session = session();
    let (lib_uri, lib) = session.open("src/lib.rs");
    let runnables = session.result("experimental/runnables", document(&lib_uri));
    let test = find(&runnables, "label", "Test tests::adds_numbers");
    assert_eq!(test["kind"], "cargo");
    assert_eq!(
        test["args"]["cargoArgs"],
        json!(["test", "--package", "fixture", "--lib"])
    );
    assert_eq!(
        test["args"]["executableArgs"],
        json!(["tests::adds_numbers", "--exact"])
    );
    let mut params = document(&lib_uri);
    params["profile"] = json!("release");
    let with_profile = session.result("experimental/runnables", params);
    let test_with_profile = find(&with_profile, "label", "Test tests::adds_numbers");
    assert_eq!(
        test_with_profile["args"]["cargoArgs"],
        json!([
            "test",
            "--package",
            "fixture",
            "--lib",
            "--profile",
            "release"
        ])
    );
    assert_eq!(
        test_with_profile["args"]["executableArgs"],
        json!(["tests::adds_numbers", "--exact"])
    );
    assert_eq!(
        test["args"]["cwd"].as_str().unwrap(),
        session.root.to_str().unwrap()
    );
    let module = find(&runnables, "label", "Test lib::tests");
    assert_eq!(
        module["location"]["targetSelectionRange"]["start"],
        position_of(&lib, "tests {", 0)
    );

    let (main_uri, main) = session.open("src/main.rs");
    let runnables = session.result(
        "experimental/runnables",
        json!({ "textDocument": { "uri": main_uri }, "position": position_of(&main, "main()", 0) }),
    );
    let run = &runnables[0];
    assert_eq!(
        run["args"]["cargoArgs"],
        json!(["run", "--package", "fixture", "--bin", "fixture"])
    );

    let lenses = session.result("textDocument/codeLens", document(&lib_uri));
    let run_lens = lenses
        .as_array()
        .unwrap()
        .iter()
        .find(|it| it["command"]["title"] == "▶ Test tests::adds_numbers")
        .unwrap_or_else(|| panic!("{lenses}"));
    assert_eq!(run_lens["command"]["command"], "rust-analyzer.runSingle");
    assert_eq!(run_lens["command"]["arguments"][0], *test);
    let usages = lenses
        .as_array()
        .unwrap()
        .iter()
        .find(|it| text_at(&lib, &it["range"]) == "shapes")
        .unwrap_or_else(|| panic!("{lenses}"));
    assert_eq!(usages["command"]["title"], "1 usage");

    let shapes_uri = session.uri("src/shapes.rs");
    let shapes = session.disk_text("src/shapes.rs");
    let lenses = session.result("textDocument/codeLens", document(&shapes_uri));
    let implementations = lenses
        .as_array()
        .unwrap()
        .iter()
        .find(|it| {
            it["range"]["start"] == position_of(&shapes, "Shape {", 0)
                && it["command"]["title"] == "2 implementations"
        })
        .unwrap_or_else(|| panic!("{lenses}"));
    assert_eq!(
        implementations["command"]["arguments"][2]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    session.close(&lib_uri);
    session.close(&main_uri);
}

#[test]
fn initialization_options_follow_the_zed_settings() {
    let options: crate::engine::InitializationOptions = serde_json::from_value(json!({
        "toolchainPath": "/opt/rust/bin",
        "linkedProjects": ["/work/other/Cargo.toml"],
        "inlayHints": { "parameterHints": false },
        "codeVision": { "referencesSlow": true },
        "rustfmt": { "useRustfmt": false, "additionalArguments": "--config max_width=80" },
        "procMacros": { "enable": true }
    }))
    .unwrap();
    assert_eq!(
        options.toolchain_path.as_deref(),
        Some("/opt/rust/bin".into())
    );
    assert_eq!(options.linked_projects, ["/work/other/Cargo.toml"]);
    assert!(!options.inlay_hints.parameter_hints);
    assert!(options.inlay_hints.type_hints && options.inlay_hints.chaining_hints);
    assert!(options.code_vision.references && options.code_vision.references_slow);
    assert!(!options.rustfmt.use_rustfmt);
    assert_eq!(
        options.rustfmt.additional_arguments,
        "--config max_width=80"
    );
    assert_eq!(
        serde_json::from_value::<crate::engine::InitializationOptions>(json!({})).unwrap(),
        crate::engine::InitializationOptions::default()
    );
}

#[test]
fn analyzes_cargo_manifests() {
    let mut session = session();
    let text = "[package]\nname = \"fixture\"\nname = \"again\"\nversion = \"0.1.0\"\ned\n\n[dependencies]\n";
    let manifest = session
        .root
        .with_file_name(DETACHED_MANIFEST_DIR)
        .join("Cargo.toml");
    let uri = lsp_types::Url::from_file_path(manifest)
        .unwrap()
        .to_string();
    let version = session.open_uri(&uri, text);
    let diagnostics = session.client.diagnostics(&uri, version);
    let redefinitions: Vec<String> = diagnostics
        .as_array()
        .unwrap()
        .iter()
        .filter(|it| it["message"] == "Property redefinition is not allowed")
        .map(|it| text_at(text, &it["range"]))
        .collect();
    assert_eq!(redefinitions, ["name", "name"]);
    let completion = session.result("textDocument/completion", at(&uri, text, "ed\n", 2));
    let edition = find(&completion["items"], "label", "edition");
    assert_eq!(text_at(text, &edition["textEdit"]["range"]), "ed");
    session.close(&uri);
}

impl Session {
    /// Sends a request that may edit the workspace, applying its edit; returns the edit and the
    /// result.
    fn edit(&mut self, method: &str, params: Value) -> (Option<Value>, Value) {
        let id = self.client.send_request(method, params);
        let message = self.client.take(|message| match message {
            Message::Response(response) => response.id == id,
            Message::Request(request) => request.method == "workspace/applyEdit",
            Message::Notification(_) => false,
        });
        match message {
            Message::Request(request) => {
                self.client.reply(request.id, json!({ "applied": true }));
                let result = self.client.response(&id).into_result().unwrap();
                (Some(request.params["edit"].clone()), result)
            }
            Message::Response(response) => (None, response.into_result().unwrap()),
            Message::Notification(_) => unreachable!(),
        }
    }
}

/// The text of `text` once the text edits of the first document change of `edit` are applied.
fn edited(text: &str, edit: &Value) -> String {
    apply_edits(text, &edit["documentChanges"][0]["edits"])
}

#[test]
fn describes_the_cargo_workspace_and_runs_its_targets() {
    let mut session = session();
    let workspace = session.result("rover/cargo/workspace", json!({}));
    let project = &workspace["projects"][0];
    assert_eq!(project["status"]["kind"], "upToDate", "{project}");
    assert!(
        project["manifestPath"]
            .as_str()
            .unwrap()
            .ends_with("rover-lsp-fixture/Cargo.toml")
    );
    let package = &project["rootPackage"];
    assert_eq!(package["name"], "fixture");
    let lib = find(&package["targets"], "kind", "lib");
    assert_eq!(lib["launchCommand"], "build");
    let bin = find(&package["targets"], "kind", "bin");
    assert_eq!(bin["launchCommand"], "run");
    assert_eq!(project["workspaceMembers"], json!([]));

    let runnable = session.result(
        "rover/cargo/runTarget",
        json!({
            "manifestPath": project["manifestPath"],
            "packageName": "fixture",
            "targetName": bin["name"],
            "targetKind": "bin"
        }),
    );
    assert_eq!(
        runnable["args"]["cargoArgs"],
        json!(["run", "--package", "fixture", "--bin", bin["name"]])
    );

    let profiles = session.result(
        "rover/cargo/profiles",
        json!({ "manifestPath": project["manifestPath"] }),
    );
    assert_eq!(
        profiles,
        json!([
            { "name": "dev", "builtin": true },
            { "name": "release", "builtin": true },
            { "name": "test", "builtin": true },
            { "name": "bench", "builtin": true },
            { "name": "ci", "inherits": "release", "builtin": false },
        ])
    );
    let runnable = session.result(
        "rover/cargo/runTarget",
        json!({
            "manifestPath": project["manifestPath"],
            "packageName": "fixture",
            "targetName": bin["name"],
            "targetKind": "bin",
            "profile": "ci"
        }),
    );
    assert_eq!(
        runnable["args"]["cargoArgs"],
        json!([
            "run",
            "--package",
            "fixture",
            "--bin",
            bin["name"],
            "--profile",
            "ci"
        ])
    );
    assert_eq!(
        session.result(
            "rover/cargo/detach",
            json!({ "manifestPath": "/nowhere/Cargo.toml" })
        ),
        json!({ "detached": false })
    );
}

fn package_features(session: &mut Session) -> Vec<(String, String, Option<String>)> {
    let workspace = session.result("rover/cargo/workspace", json!({}));
    let mut features: Vec<_> = workspace["projects"][0]["rootPackage"]["features"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| {
            (
                it["name"].as_str().unwrap().to_owned(),
                it["state"].as_str().unwrap().to_owned(),
                it["source"].as_str().map(str::to_owned),
            )
        })
        .collect();
    features.sort();
    features
}

#[test]
fn enables_default_features_and_resets_toggled_ones() {
    let mut session = session();
    let workspace = session.result("rover/cargo/workspace", json!({}));
    let project = &workspace["projects"][0];
    let manifest_path = project["manifestPath"].clone();
    let package_id = project["rootPackage"]["id"].clone();
    let feature = |name: &str, state: &str, source: Option<&str>| {
        (name.to_owned(), state.to_owned(), source.map(str::to_owned))
    };
    let defaults = [
        feature("default", "enabled", Some("default")),
        feature("tls-openssl", "disabled", None),
        feature("tls-rustls", "enabled", Some("implied")),
    ];
    assert_eq!(package_features(&mut session), defaults);

    let modify = |state: &str, exclusive: bool| {
        json!({
            "manifestPath": manifest_path,
            "packageId": package_id,
            "features": ["tls-openssl"],
            "state": state,
            "exclusive": exclusive,
        })
    };
    let result = session.result("rover/cargo/modifyFeatures", modify("enabled", false));
    assert_eq!(result["applied"], true);
    assert_eq!(
        package_features(&mut session)[1],
        feature("tls-openssl", "enabled", Some("user"))
    );

    let result = session.result(
        "rover/cargo/resetFeatures",
        json!({ "manifestPath": manifest_path, "packageId": package_id }),
    );
    assert_eq!(result["applied"], true);
    assert_eq!(package_features(&mut session), defaults);

    session.result("rover/cargo/modifyFeatures", modify("enabled", true));
    session.result(
        "rover/cargo/resetFeatures",
        json!({ "manifestPath": manifest_path }),
    );
    assert_eq!(package_features(&mut session), defaults);

    assert_eq!(
        session.result("rover/cargo/attachCandidates", json!({})),
        json!([])
    );
}

#[test]
fn shows_expression_types_and_surrounds_selections() {
    let mut session = session();
    let text = "fn check() -> usize {\n    let s = String::new();\n    s.len()\n}\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let types = session.result("rover/expressionType", at(&uri, text, "String::new()", 9));
    let call = find(&types["expressions"], "text", "String::new()");
    assert_eq!(call["ty"], "String");

    let statement = json!({
        "start": position_of(text, "s.len()", 0),
        "end": position_of(text, "s.len()", 7)
    });
    let surrounders = session.result(
        "rover/surroundWith/list",
        json!({ "textDocument": { "uri": uri }, "selection": statement }),
    );
    let parentheses = find(&surrounders["items"], "id", "RsWithParenthesesSurrounder");
    assert_eq!(parentheses["category"], "expression");
    let (edit, result) = session.edit(
        "rover/surroundWith/apply",
        json!({
            "textDocument": { "uri": uri },
            "selection": statement,
            "surrounderId": "RsWithParenthesesSurrounder"
        }),
    );
    assert_eq!(result["applied"], true);
    assert!(edited(text, &edit.unwrap()).contains("(s.len())"));
    session.close(&uri);
}

#[test]
fn joins_lines_and_completes_statements() {
    let mut session = session();
    let text = "fn check() -> i32 {\n    let a =\n        1;\n    a\n}\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let caret = position_of(text, "let a =", 7);
    let (edit, result) = session.edit(
        "rover/joinLines",
        json!({ "textDocument": { "uri": uri }, "ranges": [{ "start": caret, "end": caret }] }),
    );
    assert_eq!(result["applied"], true);
    assert!(edited(text, &edit.unwrap()).contains("let a = 1;"));

    let (edit, result) = session.edit(
        "rover/moveStatement",
        json!({
            "textDocument": { "uri": uri },
            "selection": { "start": position_of(text, "    a\n", 4), "end": position_of(text, "    a\n", 4) },
            "direction": "up"
        }),
    );
    assert_eq!(result["applied"], true, "{result}");
    let moved = edited(text, &edit.unwrap());
    assert!(
        moved.find("    a\n").unwrap() < moved.find("let a").unwrap(),
        "{moved}"
    );
    session.close(&uri);

    let text = "fn check() {\n    let x = 1\n}\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let (edit, result) = session.edit("rover/smartEnter", at(&uri, text, "let x = 1", 9));
    assert_eq!(result["applied"], true);
    assert!(edited(text, &edit.unwrap()).contains("let x = 1;"));
    session.close(&uri);
}

#[test]
fn runs_interactive_refactorings() {
    let mut session = session();
    let text = "pub struct Point {\n    x: i32,\n    y: i32,\n}\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let caret = position_of(text, "Point", 1);
    let prepared = session.result(
        "rover/refactoring/prepare",
        json!({
            "kind": "generateConstructor",
            "textDocument": { "uri": uri },
            "selection": { "start": caret, "end": caret }
        }),
    );
    assert_eq!(prepared["data"]["kind"], "memberChooser", "{prepared}");
    let members: Vec<&str> = prepared["data"]["members"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["label"].as_str().unwrap())
        .collect();
    assert_eq!(members.len(), 2, "{members:?}");
    let (edit, result) = session.edit(
        "rover/refactoring/apply",
        json!({
            "sessionId": prepared["sessionId"],
            "input": { "kind": "memberChooser", "selected": [0, 1] }
        }),
    );
    assert_eq!(result["status"], "applied", "{result}");
    let generated = edited(text, &edit.unwrap());
    assert!(
        generated.contains("pub fn new(x: i32, y: i32) -> Self"),
        "{generated}"
    );
    session.close(&uri);

    let text = "fn check() -> i32 {\n    let a = 1;\n    a + 2\n}\n";
    let (uri, _) = session.open_text(PLAYGROUND, text);
    let prepared = session.result(
        "rover/refactoring/prepare",
        json!({
            "kind": "inline",
            "textDocument": { "uri": uri },
            "selection": { "start": position_of(text, "a + 2", 0), "end": position_of(text, "a + 2", 0) }
        }),
    );
    assert_eq!(prepared["data"]["kind"], "inline", "{prepared}");
    assert_eq!(prepared["data"]["symbolKind"], "variable");
    let (edit, result) = session.edit(
        "rover/refactoring/apply",
        json!({
            "sessionId": prepared["sessionId"],
            "input": { "kind": "inline", "mode": "inlineAllAndRemove" }
        }),
    );
    assert_eq!(result["status"], "applied", "{result}");
    let inlined = edited(text, &edit.unwrap());
    assert!(
        inlined.contains("1 + 2") && !inlined.contains("let a"),
        "{inlined}"
    );
    session.close(&uri);
}
