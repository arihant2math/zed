//! End-to-end tests that drive a real `rover-lsp` binary through Zed's project, buffer and LSP
//! plumbing on a Cargo project on disk.
//!
//! The tests need a built server: set `ROVER_LSP_PATH` (see `script/rover-e2e`). Without it they
//! print why and pass without doing anything.

use std::{
    cell::RefCell,
    future::Future,
    ops::Range,
    path::{Path, PathBuf},
    rc::Rc,
    sync::Arc,
    time::{Duration, Instant},
};

use futures::{FutureExt as _, future::join_all};
use gpui::{AppContext as _, BorrowAppContext as _, Entity, TestAppContext};
use language::{Buffer, LspAdapterDelegate, LspInstaller as _, PointUtf16, ToPointUtf16 as _};
use lsp::{DiagnosticSeverity, LanguageServerId};
use managed_resources::ManagedResourceStore;
use project::{
    CompletionSource, DEFAULT_COMPLETION_CONTEXT, InlayHintLabel, InvalidationStrategy,
    LspStoreEvent, PrepareRenameResponse, Project,
    lsp_store::{LocalLspAdapterDelegate, OpenLspBufferHandle, lsp_ext_command::GetLspRunnables},
};
use serde_json::json;
use settings::{BinarySettings, LspSettings, SettingsStore};

use crate::rover::{ROVER_SERVER_NAME, RoverLspAdapter};

const TIMEOUT: Duration = Duration::from_secs(120);
const POLL_INTERVAL: Duration = Duration::from_millis(50);

const CARGO_TOML: &str = r#"[package]
name = "rover_e2e"
version = "0.1.0"
edition = "2021"

[dependencies]
"#;

const MAIN_RS: &str = r#"mod shapes;

use shapes::Circle;

fn main() {
    let circle = Circle::new(2.0);
    let area = circle.area();
    let label = "héllo 🦀"; let doubled = area * 2.0;
    println!("{label} {doubled}");
    let mismatch: i32 = "text";
    let unused = 1;
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_works() {}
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

fn rover_lsp_path() -> Option<PathBuf> {
    match std::env::var_os("ROVER_LSP_PATH") {
        Some(path) if !path.is_empty() => {
            let path = PathBuf::from(path);
            assert!(
                path.is_file(),
                "ROVER_LSP_PATH points to a missing file: {path:?}"
            );
            Some(path)
        }
        _ => {
            eprintln!(
                "skipping the rover-lsp end-to-end test: ROVER_LSP_PATH is not set (run script/rover-e2e)"
            );
            None
        }
    }
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    project: Entity<Project>,
    /// Debug renderings of the language server updates the `LspStore` emitted.
    updates: Rc<RefCell<Vec<String>>>,
}

impl Fixture {
    async fn new(server_path: &Path, cx: &mut TestAppContext) -> Self {
        cx.executor().allow_parking();
        cx.update(|cx| {
            let store = SettingsStore::test(cx);
            cx.set_global(store);
            cx.update_global::<SettingsStore, _>(|store, cx| {
                store.update_user_settings(cx, |settings| {
                    settings.project.lsp.0.insert(
                        "rover".into(),
                        LspSettings {
                            binary: Some(BinarySettings {
                                path: Some(server_path.to_string_lossy().into_owned()),
                                ..BinarySettings::default()
                            }),
                            ..LspSettings::default()
                        },
                    );
                });
            });
        });

        let dir = tempfile::tempdir().expect("creating the fixture directory");
        let root = dir.path().canonicalize().unwrap().join("rover_e2e");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("Cargo.toml"), CARGO_TOML).unwrap();
        std::fs::write(root.join("src/main.rs"), MAIN_RS).unwrap();
        std::fs::write(root.join("src/shapes.rs"), SHAPES_RS).unwrap();

        let fs = fs::RealFs::new(None, cx.executor());
        let project = Project::test(fs.clone(), [root.as_path()], cx).await;
        let languages = project.read_with(cx, |project, _| project.languages().clone());
        languages.register_native_grammars([("rust", tree_sitter_rust::LANGUAGE)]);
        cx.update(|cx| {
            let resources = cx.new(|_| ManagedResourceStore::default());
            crate::init(languages, fs, resources, cx);
        });

        let updates = Rc::new(RefCell::new(Vec::new()));
        cx.update(|cx| {
            let updates = updates.clone();
            let lsp_store = project.read(cx).lsp_store();
            cx.subscribe(&lsp_store, move |_, event, _| {
                if let LspStoreEvent::LanguageServerUpdate { message, .. } = event {
                    updates.borrow_mut().push(format!("{message:?}"));
                }
            })
            .detach();
        });

        Self {
            _dir: dir,
            root,
            project,
            updates,
        }
    }

    async fn open(
        &self,
        path: &str,
        cx: &mut TestAppContext,
    ) -> (Entity<Buffer>, OpenLspBufferHandle) {
        let path = self.root.join(path);
        let open = self.project.update(cx, |project, cx| {
            project.open_local_buffer_with_lsp(path, cx)
        });
        within(cx, "opening a buffer", open).await.unwrap()
    }

    fn server_id(
        &self,
        buffer: &Entity<Buffer>,
        cx: &mut TestAppContext,
    ) -> Option<LanguageServerId> {
        self.project.update(cx, |project, cx| {
            buffer.update(cx, |buffer, cx| {
                project.language_server_id_for_name(buffer, &ROVER_SERVER_NAME, cx)
            })
        })
    }
}

/// Awaits `future`, failing the test after [`TIMEOUT`].
///
/// A short timer keeps ticking so that the test scheduler never parks long enough to treat the
/// wait for the server process as a deadlock.
async fn within<T>(cx: &TestAppContext, what: &str, future: impl Future<Output = T>) -> T {
    let executor = cx.executor();
    let started = Instant::now();
    let mut future = std::pin::pin!(future.fuse());
    loop {
        let mut tick = executor.timer(POLL_INTERVAL).fuse();
        futures::select_biased! {
            output = future => return output,
            _ = tick => {}
        }
        assert!(
            started.elapsed() < TIMEOUT,
            "timed out after {TIMEOUT:?} while {what}"
        );
    }
}

/// Polls `check` until it returns a value, failing the test after [`TIMEOUT`].
async fn wait_until<T>(
    cx: &mut TestAppContext,
    what: &str,
    mut check: impl FnMut(&mut TestAppContext) -> Option<T>,
) -> T {
    let started = Instant::now();
    loop {
        if let Some(value) = check(cx) {
            return value;
        }
        assert!(
            started.elapsed() < TIMEOUT,
            "timed out after {TIMEOUT:?} while waiting for {what}"
        );
        cx.executor().timer(POLL_INTERVAL).await;
    }
}

/// The UTF-16 position of the `occurrence`-th match of `needle`, plus `offset` UTF-16 units.
fn position(buffer: &Entity<Buffer>, needle: &str, offset: u32, cx: &TestAppContext) -> PointUtf16 {
    buffer.read_with(cx, |buffer, _| {
        let text = buffer.text();
        let start = text
            .find(needle)
            .unwrap_or_else(|| panic!("{needle:?} not found in {text}"));
        let mut point = start.to_point_utf16(&buffer.snapshot());
        point.column += offset;
        point
    })
}

fn text_in(buffer: &Entity<Buffer>, range: Range<language::Anchor>, cx: &TestAppContext) -> String {
    buffer.read_with(cx, |buffer, _| {
        buffer.text_for_range(range).collect::<String>()
    })
}

fn utf16_range(
    buffer: &Entity<Buffer>,
    range: &Range<language::Anchor>,
    cx: &TestAppContext,
) -> Range<PointUtf16> {
    buffer.read_with(cx, |buffer, _| {
        range.start.to_point_utf16(buffer)..range.end.to_point_utf16(buffer)
    })
}

fn buffer_diagnostics(
    buffer: &Entity<Buffer>,
    cx: &TestAppContext,
) -> Vec<(Range<PointUtf16>, DiagnosticSeverity, String)> {
    buffer.read_with(cx, |buffer, _| {
        let snapshot = buffer.snapshot();
        snapshot
            .diagnostics_in_range::<_, PointUtf16>(0..snapshot.len(), false)
            .map(|entry| {
                (
                    entry.range,
                    entry.diagnostic.severity,
                    entry.diagnostic.message.to_string(),
                )
            })
            .collect()
    })
}

fn find_diagnostic<'a>(
    diagnostics: &'a [(Range<PointUtf16>, DiagnosticSeverity, String)],
    message: &str,
) -> Option<&'a (Range<PointUtf16>, DiagnosticSeverity, String)> {
    diagnostics
        .iter()
        .find(|(_, _, text)| text.contains(message))
}

#[gpui::test]
async fn test_rover_lsp_binary_discovery(cx: &mut TestAppContext) {
    let Some(server_path) = rover_lsp_path() else {
        return;
    };
    let fixture = Fixture::new(&server_path, cx).await;
    let delegate: Arc<dyn LspAdapterDelegate> = fixture.project.update(cx, |project, cx| {
        let worktree = project.worktrees(cx).next().unwrap();
        project.lsp_store().update(cx, |store, cx| {
            LocalLspAdapterDelegate::from_local_lsp(store.as_local().unwrap(), &worktree, cx)
        })
    });
    let async_cx = cx.to_async();
    let binary = within(
        cx,
        "discovering rover-lsp",
        RoverLspAdapter.check_if_user_installed(&delegate, None, &async_cx),
    )
    .await
    .expect("RoverLspAdapter finds the binary named by ROVER_LSP_PATH");
    assert_eq!(binary.path, server_path);
    assert_eq!(binary.arguments, ["--stdio"]);
}

#[gpui::test]
async fn test_rover_lsp_end_to_end(cx: &mut TestAppContext) {
    let Some(server_path) = rover_lsp_path() else {
        return;
    };
    let fixture = Fixture::new(&server_path, cx).await;
    let project = fixture.project.clone();
    let (buffer, _handle) = fixture.open("src/main.rs", cx).await;

    let server_id = wait_until(cx, "rover-lsp to start", |cx| {
        fixture.server_id(&buffer, cx)
    })
    .await;
    let servers = project.read_with(cx, |project, cx| {
        project
            .language_server_statuses(cx)
            .map(|(_, status)| status.name.clone())
            .collect::<Vec<_>>()
    });
    assert_eq!(
        servers,
        [ROVER_SERVER_NAME],
        "only rover-lsp runs for Rust files, rust-analyzer stays off"
    );
    let lsp_store = project.read_with(cx, |project, _| project.lsp_store());
    let server = lsp_store
        .read_with(cx, |store, _| store.language_server_for_id(server_id))
        .unwrap();
    assert_eq!(server.binary().path, server_path);
    assert_eq!(
        server.capabilities().position_encoding,
        Some(lsp::PositionEncodingKind::UTF16)
    );

    // Diagnostics are published once the Cargo project is loaded.
    let diagnostics = wait_until(cx, "rover diagnostics", |cx| {
        let published = buffer_diagnostics(&buffer, cx);
        (find_diagnostic(&published, "mismatched types").is_some()
            && find_diagnostic(&published, "`unused` is never used").is_some())
        .then_some(published)
    })
    .await;
    let (range, severity, _) = find_diagnostic(&diagnostics, "mismatched types").unwrap();
    assert_eq!(*severity, DiagnosticSeverity::ERROR);
    assert_eq!(*range, PointUtf16::new(9, 24)..PointUtf16::new(9, 30));
    let (range, severity, message) =
        find_diagnostic(&diagnostics, "`unused` is never used").unwrap();
    assert_eq!(*severity, DiagnosticSeverity::WARNING);
    assert_eq!(*range, PointUtf16::new(10, 8)..PointUtf16::new(10, 14));
    assert!(message.contains("`unused`"), "{message}");
    assert!(
        find_diagnostic(&diagnostics, "File not found for module").is_none(),
        "stale diagnostics from before the project load must be replaced: {diagnostics:?}"
    );
    assert!(
        fixture.updates.borrow().iter().any(|update| {
            update.starts_with("CustomNotification(")
                && update.contains("\"rover/cargoProjectsChanged\"")
        }),
        "rover/cargoProjectsChanged reaches the LspStore: {:?}",
        fixture.updates.borrow()
    );

    // Hover after a non-BMP character exercises the UTF-16 position encoding.
    let doubled = position(&buffer, "doubled =", 0, cx);
    assert_eq!(doubled, PointUtf16::new(7, 32));
    let hover = project.update(cx, |project, cx| {
        project.hover(&buffer, PointUtf16::new(7, 36), cx)
    });
    let hovers = within(cx, "hovering", hover).await.unwrap_or_default();
    let hover = hovers.first().expect("hover over `doubled`");
    let text = hover
        .contents
        .iter()
        .map(|block| block.text.as_str())
        .collect::<String>();
    assert!(text.contains("doubled: f64"), "{text}");
    let range = hover.range.clone().expect("hover range");
    assert_eq!(
        utf16_range(&buffer, &range, cx),
        doubled..PointUtf16::new(7, 39)
    );
    assert_eq!(text_in(&buffer, range, cx), "doubled");

    // Go to definition across files.
    let area_call = position(&buffer, "area()", 1, cx);
    let definitions = project.update(cx, |project, cx| {
        project.definitions(&buffer, area_call, cx)
    });
    let definitions = within(cx, "going to definition", definitions)
        .await
        .unwrap()
        .unwrap_or_default();
    let [definition] = definitions.as_slice() else {
        panic!("expected one definition, got {definitions:?}");
    };
    let target = &definition.target;
    let target_path = target
        .buffer
        .read_with(cx, |buffer, cx| buffer.file().unwrap().full_path(cx));
    assert!(target_path.ends_with("src/shapes.rs"), "{target_path:?}");
    assert_eq!(text_in(&target.buffer, target.range.clone(), cx), "area");
    assert_eq!(
        utf16_range(&target.buffer, &target.range, cx).start,
        PointUtf16::new(9, 11)
    );

    // Find references.
    let circle = position(&buffer, "circle =", 0, cx);
    let references = project.update(cx, |project, cx| project.references(&buffer, circle, cx));
    let references = within(cx, "finding references", references)
        .await
        .unwrap()
        .unwrap_or_default();
    let mut rows = references
        .iter()
        .map(|location| {
            assert_eq!(location.buffer, buffer);
            assert_eq!(text_in(&buffer, location.range.clone(), cx), "circle");
            utf16_range(&buffer, &location.range, cx).start.row
        })
        .collect::<Vec<_>>();
    rows.sort();
    assert_eq!(rows, [5, 6]);

    // Inlay hints.
    let hint_tasks = lsp_store.update(cx, |store, cx| {
        let range =
            buffer.read(cx).anchor_before(0)..buffer.read(cx).anchor_after(buffer.read(cx).len());
        store.inlay_hints(
            InvalidationStrategy::None,
            buffer.clone(),
            vec![range],
            None,
            cx,
        )
    });
    let hints = within(
        cx,
        "fetching inlay hints",
        join_all(hint_tasks.into_values()),
    )
    .await;
    let hints = hints
        .into_iter()
        .flat_map(|hints| hints.unwrap().into_values().flatten())
        .map(|(_, hint)| {
            let label = match &hint.label {
                InlayHintLabel::String(label) => label.clone(),
                InlayHintLabel::LabelParts(parts) => {
                    parts.iter().map(|part| part.value.as_str()).collect()
                }
            };
            let position = buffer.read_with(cx, |buffer, _| hint.position.to_point_utf16(buffer));
            (position, label, hint.padding_left, hint.padding_right)
        })
        .collect::<Vec<_>>();
    for expected in [
        (PointUtf16::new(5, 14), ": Circle", false, false),
        (PointUtf16::new(5, 29), "radius:", false, true),
        (PointUtf16::new(6, 12), ": f64", false, false),
        (PointUtf16::new(7, 39), ": f64", false, false),
    ] {
        assert!(
            hints.iter().any(|(position, label, left, right)| {
                (*position, label.as_str(), *left, *right) == expected
            }),
            "missing inlay hint {expected:?} in {hints:?}"
        );
    }

    // Semantic tokens, decoded with the legend the server advertised.
    let tokens = lsp_store.update(cx, |store, cx| store.semantic_tokens(buffer.clone(), cx));
    let tokens = within(cx, "fetching semantic tokens", tokens)
        .await
        .unwrap();
    let tokens = tokens
        .tokens
        .and_then(|mut tokens| tokens.remove(&server_id))
        .expect("semantic tokens from rover-lsp");
    let legend = match server.capabilities().semantic_tokens_provider {
        Some(lsp::SemanticTokensServerCapabilities::SemanticTokensOptions(options)) => {
            options.legend
        }
        other => panic!("unexpected semantic tokens capability {other:?}"),
    };
    let token_types = tokens
        .iter()
        .map(|token| {
            (
                text_in(&buffer, token.range.clone(), cx),
                legend.token_types[token.token_type.0 as usize]
                    .as_str()
                    .to_owned(),
            )
        })
        .collect::<Vec<_>>();
    for expected in [
        ("Circle", "struct"),
        ("main", "function"),
        ("fn", "keyword"),
    ] {
        assert!(
            token_types
                .iter()
                .any(|(text, ty)| (text.as_str(), ty.as_str()) == expected),
            "missing semantic token {expected:?} in {token_types:?}"
        );
    }
    let line_tokens = tokens
        .iter()
        .map(|token| {
            (
                utf16_range(&buffer, &token.range, cx),
                text_in(&buffer, token.range.clone(), cx),
            )
        })
        .filter(|(range, _)| range.start.row == 7)
        .collect::<Vec<_>>();
    let doubled_end = PointUtf16::new(7, 39);
    assert!(
        line_tokens.contains(&(PointUtf16::new(7, 32)..doubled_end, "doubled".to_owned())),
        "tokens after the crab emoji are placed in UTF-16 columns: {line_tokens:?}"
    );

    // Document symbols.
    let symbols = project.update(cx, |project, cx| project.document_symbols(&buffer, cx));
    let symbols = within(cx, "fetching document symbols", symbols)
        .await
        .unwrap();
    let summary = |symbols: &[project::DocumentSymbol]| {
        symbols
            .iter()
            .map(|symbol| {
                (
                    language::symbol_kind_to_lsp(symbol.kind),
                    symbol.name.clone(),
                    symbol.range.start.0.row,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(
        summary(&symbols),
        [
            (lsp::SymbolKind::MODULE, "shapes".to_owned(), 0),
            (lsp::SymbolKind::FUNCTION, "main()".to_owned(), 4),
            (lsp::SymbolKind::MODULE, "tests".to_owned(), 13),
        ]
    );
    assert_eq!(
        summary(&symbols[2].children),
        [(lsp::SymbolKind::FUNCTION, "it_works()".to_owned(), 15)]
    );

    // Runnables, as the editor requests them for its gutter and task modal.
    let runnables = project.update(cx, |project, cx| {
        let buffer_id = buffer.read(cx).remote_id();
        project.request_lsp(
            buffer.clone(),
            project::LanguageServerToQuery::Other(server_id),
            GetLspRunnables {
                buffer_id,
                position: None,
                server_id,
            },
            cx,
        )
    });
    let runnables = within(cx, "fetching runnables", runnables).await.unwrap();
    let tasks = runnables
        .runnables
        .iter()
        .map(|(_, task)| {
            (
                task.label.as_str(),
                task.command.as_str(),
                task.args.clone(),
            )
        })
        .collect::<Vec<_>>();
    assert!(
        tasks
            .iter()
            .any(|(label, command, args)| *label == "Run rover_e2e"
                && *command == "cargo"
                && args.starts_with(&["run".into(), "--package".into(), "rover_e2e".into()])),
        "{tasks:?}"
    );
    assert!(
        tasks
            .iter()
            .any(|(label, _, args)| *label == "Test tests::it_works"
                && args.contains(&"tests::it_works".to_owned())),
        "{tasks:?}"
    );

    // `rover/*` requests in the shapes `crates/rover_ui` sends.
    let uri = lsp::Uri::from_file_path(fixture.root.join("src/main.rs")).unwrap();
    let area = position(&buffer, "circle.area", 0, cx);
    let expression_type = lsp_store.update(cx, |store, cx| {
        store.request_custom(
            server_id,
            "rover/expressionType".into(),
            json!({
                "textDocument": { "uri": uri },
                "position": { "line": area.row, "character": area.column },
            }),
            cx,
        )
    });
    let expression_type = within(cx, "rover/expressionType", expression_type)
        .await
        .unwrap();
    let expressions = expression_type["expressions"].as_array().unwrap();
    assert!(
        expressions
            .iter()
            .any(|expression| expression["text"] == "circle.area()" && expression["ty"] == "f64"),
        "{expression_type:#}"
    );
    let workspace = lsp_store.update(cx, |store, cx| {
        store.request_custom(server_id, "rover/cargo/workspace".into(), json!({}), cx)
    });
    let workspace = within(cx, "rover/cargo/workspace", workspace)
        .await
        .unwrap();
    let project_json = &workspace["projects"][0];
    assert_eq!(
        project_json["presentableName"], "rover_e2e",
        "{workspace:#}"
    );
    assert_eq!(project_json["status"]["kind"], "upToDate", "{workspace:#}");
    assert_eq!(
        project_json["rootPackage"]["name"], "rover_e2e",
        "{workspace:#}"
    );

    // Quick fix for the unused variable, resolved and applied through `codeAction/resolve`.
    let unused = position(&buffer, "unused", 0, cx);
    let actions = project.update(cx, |project, cx| {
        let range = buffer.read_with(cx, |buffer, _| {
            buffer.anchor_before(unused)..buffer.anchor_before(unused)
        });
        project.code_actions(&buffer, range, None, cx)
    });
    let actions = within(cx, "fetching code actions", actions)
        .await
        .unwrap()
        .unwrap_or_default();
    let titles = actions
        .iter()
        .map(|action| action.lsp_action.title().to_owned())
        .collect::<Vec<_>>();
    let action = actions
        .into_iter()
        .find(|action| action.lsp_action.title() == "Rename to `_unused`")
        .unwrap_or_else(|| panic!("no quick fix for the unused variable in {titles:?}"));
    assert_eq!(
        action.lsp_action.action_kind(),
        Some(lsp::CodeActionKind::QUICKFIX)
    );
    let transaction = project.update(cx, |project, cx| {
        project.apply_code_action(buffer.clone(), action, true, cx)
    });
    let transaction = within(cx, "applying a code action", transaction)
        .await
        .unwrap();
    assert!(transaction.0.contains_key(&buffer));
    assert!(
        buffer.read_with(cx, |buffer, _| buffer
            .text()
            .contains("    let _unused = 1;\n")),
        "{}",
        buffer.read_with(cx, |buffer, _| buffer.text())
    );
    wait_until(cx, "the unused variable warning to go away", |cx| {
        let published = buffer_diagnostics(&buffer, cx);
        (find_diagnostic(&published, "`unused` is never used").is_none()
            && find_diagnostic(&published, "mismatched types").is_some())
        .then_some(())
    })
    .await;

    // Rename a local variable.
    let circle = position(&buffer, "circle =", 0, cx);
    let prepared = project.update(cx, |project, cx| {
        project.prepare_rename(buffer.clone(), circle, cx)
    });
    match within(cx, "preparing a rename", prepared).await.unwrap() {
        PrepareRenameResponse::Success { range, .. } => {
            assert_eq!(text_in(&buffer, range, cx), "circle");
        }
        other => panic!("unexpected prepareRename response {other:?}"),
    }
    let renamed = project.update(cx, |project, cx| {
        project.perform_rename(buffer.clone(), circle, "disk".into(), None, cx)
    });
    let transaction = within(cx, "renaming", renamed).await.unwrap();
    assert!(transaction.0.contains_key(&buffer));
    let text = buffer.read_with(cx, |buffer, _| buffer.text());
    assert!(
        text.contains("let disk = Circle::new(2.0);\n    let area = disk.area();"),
        "{text}"
    );
    assert!(!text.contains("circle"), "{text}");

    // Member completion.
    let after_dot = position(&buffer, "disk.area", "disk.".len() as u32, cx);
    let completions = project.update(cx, |project, cx| {
        project.completions(&buffer, after_dot, DEFAULT_COMPLETION_CONTEXT, cx)
    });
    let completions = within(cx, "completing a method", completions)
        .await
        .unwrap()
        .into_iter()
        .flat_map(|response| response.completions)
        .collect::<Vec<_>>();
    let labels = completions
        .iter()
        .map(|completion| completion.label.text.clone())
        .collect::<Vec<_>>();
    assert_eq!(
        labels.first().map(String::as_str),
        Some("area(&self) -> f64")
    );
    assert!(
        labels.contains(&"into(self) -> _ of Into<_>".to_owned()),
        "{labels:?}"
    );

    // Completion of an unimported type: the main edit plus the auto-import from
    // `completionItem/resolve`, applied the way the editor confirms a completion.
    let unused_line = position(&buffer, "    let _unused", 0, cx);
    buffer.update(cx, |buffer, cx| {
        buffer.edit(
            [(unused_line..unused_line, "    let _map = HashMa;\n")],
            None,
            cx,
        )
    });
    let typed = position(&buffer, "HashMa;", "HashMa".len() as u32, cx);
    let completions = project.update(cx, |project, cx| {
        project.completions(&buffer, typed, DEFAULT_COMPLETION_CONTEXT, cx)
    });
    let completions = within(cx, "completing a type", completions)
        .await
        .unwrap()
        .into_iter()
        .flat_map(|response| response.completions)
        .collect::<Vec<_>>();
    let index = completions
        .iter()
        .position(|completion| completion.new_text == "HashMap")
        .unwrap_or_else(|| {
            panic!(
                "no HashMap completion in {:?}",
                completions
                    .iter()
                    .map(|completion| completion.label.text.as_str())
                    .collect::<Vec<_>>()
            )
        });
    let completion = &completions[index];
    assert!(matches!(
        completion.source,
        CompletionSource::Lsp { server_id: id, .. } if id == server_id
    ));
    assert_eq!(
        text_in(&buffer, completion.replace_range.clone(), cx),
        "HashMa"
    );
    let replace_range = completion.replace_range.clone();
    buffer.update(cx, |buffer, cx| {
        buffer.edit([(replace_range.clone(), "HashMap")], None, cx)
    });
    let completions = Rc::new(RefCell::new(completions.into_boxed_slice()));
    let additional_edits = lsp_store.update(cx, |store, cx| {
        store.apply_additional_edits_for_completion(
            buffer.clone(),
            completions,
            index,
            true,
            vec![replace_range],
            cx,
        )
    });
    within(cx, "applying additional completion edits", additional_edits)
        .await
        .unwrap()
        .expect("the auto-import edit");
    let text = buffer.read_with(cx, |buffer, _| buffer.text());
    assert!(
        text.starts_with("mod shapes;\n\nuse std::collections::HashMap;\nuse shapes::Circle;\n"),
        "{text}"
    );
    assert!(text.contains("    let _map = HashMap;\n"), "{text}");
    wait_until(cx, "the unresolved reference to go away", |cx| {
        let published = buffer_diagnostics(&buffer, cx);
        (find_diagnostic(&published, "Unresolved reference").is_none()
            && find_diagnostic(&published, "mismatched types").is_some())
        .then_some(())
    })
    .await;

    // The server's view of the edited buffer stays in sync.
    let doubled = position(&buffer, "doubled =", 3, cx);
    let hover = project.update(cx, |project, cx| project.hover(&buffer, doubled, cx));
    let hovers = within(cx, "hovering after edits", hover)
        .await
        .unwrap_or_default();
    assert!(
        hovers
            .iter()
            .flat_map(|hover| &hover.contents)
            .any(|block| block.text.contains("doubled: f64")),
        "{hovers:?}"
    );
}
