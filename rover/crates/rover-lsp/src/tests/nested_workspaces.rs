//! A repository whose root workspace doesn't include an independent firmware workspace nested
//! in it, which cross-compiles for a bare-metal target set in its `.cargo/config.toml`.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use super::TestClient;
use super::engine::{at, copy_dir, find, position_of};
use crate::engine::RoverEngine;
use crate::transport::error_code;

const ENGINE_TIMEOUT: Duration = Duration::from_secs(900);

struct Session {
    client: TestClient,
    /// The workspace folder.
    root: PathBuf,
    /// A standalone package next to the copy of the fixture, outside of the workspace folder.
    outside: PathBuf,
    version: i32,
}

impl Session {
    /// Copies the fixture next to the test binary as `name` and opens its directory `folder`
    /// as the workspace folder.
    fn start(name: &str, folder: &str) -> Session {
        let copy = std::env::current_exe()
            .unwrap()
            .parent()
            .unwrap()
            .join(name);
        let outside = copy.with_file_name(format!("{name}-outside"));
        for dir in [&copy, &outside] {
            if dir.exists() {
                std::fs::remove_dir_all(dir).unwrap();
            }
        }
        copy_dir(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("testdata/nested_embedded"),
            &copy,
        );
        std::fs::create_dir_all(outside.join("src")).unwrap();
        std::fs::write(
            outside.join("Cargo.toml"),
            "[package]\nname = \"outside\"\nversion = \"0.1.0\"\n\n[workspace]\n",
        )
        .unwrap();
        std::fs::write(outside.join("src/lib.rs"), "pub fn outside() {}\n").unwrap();
        let root = copy.join(folder).canonicalize().unwrap();
        let outside = outside.canonicalize().unwrap();
        let mut client =
            TestClient::start_with_timeout(Arc::new(RoverEngine::new()), ENGINE_TIMEOUT);
        let root_uri = lsp_types::Url::from_directory_path(&root).unwrap();
        client.result(
            "initialize",
            json!({
                "processId": null,
                "rootUri": root_uri,
                "capabilities": {
                    "textDocument": { "definition": { "linkSupport": true } },
                    "experimental": { "serverStatusNotification": true }
                }
            }),
        );
        client.notify("initialized", json!({}));
        Session {
            client,
            root,
            outside,
            version: 0,
        }
    }

    /// The next status reporting that the projects are loaded.
    fn loaded_status(&mut self) -> Value {
        loop {
            let status = self.client.notification("experimental/serverStatus");
            if status["quiescent"] == true {
                return status;
            }
        }
    }

    fn uri(&self, relative: &str) -> String {
        uri_of(&self.root.join(relative))
    }

    /// Opens `relative` with its text on disk, returning its URI, text and version.
    fn open(&mut self, relative: &str) -> (String, String, i32) {
        let text = std::fs::read_to_string(self.root.join(relative)).unwrap();
        self.open_text(relative, text)
    }

    fn open_text(&mut self, relative: &str, text: String) -> (String, String, i32) {
        let uri = self.uri(relative);
        self.open_uri(uri, text)
    }

    fn open_uri(&mut self, uri: String, text: String) -> (String, String, i32) {
        self.version += 1;
        self.client.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri, "languageId": "rust", "version": self.version, "text": text
                }
            }),
        );
        (uri, text, self.version)
    }

    fn close(&mut self, uri: &str) {
        self.client.notify(
            "textDocument/didClose",
            json!({ "textDocument": { "uri": uri } }),
        );
    }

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

    fn shutdown(mut self) {
        let _ = self.client.request("shutdown", Value::Null);
        self.client.notify("exit", Value::Null);
    }

    fn hover(&mut self, uri: &str, text: &str, needle: &str, shift: usize) -> String {
        let hover = self.result("textDocument/hover", at(uri, text, needle, shift));
        hover["contents"]["value"].as_str().unwrap_or("").to_owned()
    }

    fn definition_path(&mut self, uri: &str, text: &str, needle: &str, shift: usize) -> String {
        let definition = self.result("textDocument/definition", at(uri, text, needle, shift));
        let target = &definition[0];
        target["targetUri"]
            .as_str()
            .or_else(|| target["uri"].as_str())
            .unwrap_or_else(|| panic!("no definition: {definition}"))
            .to_owned()
    }
}

fn uri_of(path: &Path) -> String {
    lsp_types::Url::from_file_path(path).unwrap().to_string()
}

/// The diagnostics other than hints.
fn problems(diagnostics: &Value) -> Vec<String> {
    diagnostics
        .as_array()
        .unwrap()
        .iter()
        .filter(|it| {
            it["severity"]
                .as_u64()
                .is_some_and(|severity| severity <= 2)
        })
        .map(|it| it["message"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn loads_nested_workspaces_with_their_target_and_the_workspace_of_opened_files() {
    let mut session = Session::start("rover-lsp-nested-fixture", ".");

    // The root, the firmware and the broken workspace are found up front; the broken one fails
    // without hiding the others, the deep one is too deep to search for.
    let status = session.loaded_status();
    let message = status["message"].as_str().unwrap().to_owned();
    assert!(
        message.starts_with("Loaded 3 Cargo project(s)"),
        "{message}"
    );
    assert!(
        message.contains("firmware (thumbv8m.main-none-eabihf, 3 members)"),
        "{message}"
    );
    assert!(message.contains("broken failed: "), "{message}");
    assert_eq!(status["health"], "warning");

    let (uri, text, version) = session.open("firmware/app/src/main.rs");
    let diagnostics = session.client.diagnostics(&uri, version);
    assert_eq!(problems(&diagnostics), Vec::<String>::new());
    assert!(
        session
            .hover(&uri, &text, "BOARD", 0)
            .contains("pub const BOARD: &str"),
    );
    assert!(
        session
            .definition_path(&uri, &text, "init()", 0)
            .ends_with("firmware/hal/src/lib.rs")
    );
    assert!(
        session
            .definition_path(&uri, &text, "AtomicU32::new", 0)
            .contains("core/src/sync/atomic")
    );
    let completion = session.result(
        "textDocument/completion",
        json!({ "textDocument": { "uri": uri }, "position": position_of(&text, "uart0.write", 6) }),
    );
    let items = completion
        .get("items")
        .cloned()
        .unwrap_or_else(|| completion.clone());
    find(&items, "label", "write");
    session.close(&uri);

    // The target has only `core` and `alloc`.
    let text = text.replacen(
        "#![no_main]\n",
        "#![no_main]\nextern crate alloc;\nextern crate std;\n",
        1,
    );
    let (uri, _, version) = session.open_text("firmware/app/src/main.rs", text);
    let diagnostics = session.client.diagnostics(&uri, version);
    assert_eq!(problems(&diagnostics), ["Can't find crate for `std`"]);
    session.close(&uri);

    let (uri, _, version) = session.open("firmware/hal/src/lib.rs");
    let diagnostics = session.client.diagnostics(&uri, version);
    assert_eq!(problems(&diagnostics), Vec::<String>::new());
    session.close(&uri);

    let (uri, _, version) = session.open("host-tool/src/main.rs");
    let diagnostics = session.client.diagnostics(&uri, version);
    assert_eq!(problems(&diagnostics), Vec::<String>::new());
    session.close(&uri);

    // Opening a file of a workspace that is not loaded loads it, unless the file is outside
    // of the workspace folders.
    let outside = uri_of(&session.outside.join("src/lib.rs"));
    let (outside, _, _) = session.open_uri(outside, "pub fn outside() {}\n".to_owned());
    let (uri, _, _) = session.open("deep/a/b/c/tool/src/lib.rs");
    let status = session.loaded_status();
    let message = status["message"].as_str().unwrap();
    assert!(
        message.starts_with("Loaded 4 Cargo project(s)"),
        "{message}"
    );
    assert!(message.contains("deep-tool (1 member)"), "{message}");
    assert!(!message.contains("outside"), "{message}");
    session.close(&uri);
    session.close(&outside);
    let (uri, text, version) = session.open("deep/a/b/c/tool/src/lib.rs");
    let diagnostics = session.client.diagnostics(&uri, version);
    assert_eq!(problems(&diagnostics), Vec::<String>::new());
    let hover = session.hover(&uri, &text, "max(", 0);
    assert!(hover.contains("fn max<T: Ord"), "{hover}");
    session.close(&uri);

    session.shutdown();
}

#[test]
fn loads_a_cross_compiled_workspace_opened_as_the_folder() {
    let mut session = Session::start("rover-lsp-nested-firmware", "firmware");
    let status = session.loaded_status();
    let message = status["message"].as_str().unwrap();
    assert!(
        message.starts_with("Loaded 1 Cargo project(s)")
            && message.ends_with(": firmware (thumbv8m.main-none-eabihf, 3 members)"),
        "{message}"
    );
    assert_eq!(status["health"], "ok");

    let (uri, text, version) = session.open("app/src/main.rs");
    let diagnostics = session.client.diagnostics(&uri, version);
    assert_eq!(problems(&diagnostics), Vec::<String>::new());
    assert!(
        session
            .definition_path(&uri, &text, "BOARD", 0)
            .ends_with("firmware/hal/src/lib.rs")
    );
    session.shutdown();
}
