use std::fs;

use anyhow::Context as _;
use gpui::{App, AppContext as _, Context, Entity, TaskExt, Window};
use language::{Capability, proto::serialize_anchor};
use multi_buffer::MultiBuffer;
use project::{
    ProjectItem,
    lsp_command::location_link_from_proto,
    lsp_store::{
        lsp_ext_command::{DocsUrls, ExpandMacro, ExpandedMacro},
        rover_ext::is_rust_lsp_server,
        rust_analyzer_ext::{cancel_flycheck, clear_flycheck, run_flycheck},
    },
};
use rpc::proto;
use text::ToPointUtf16;
use url::Url;

use crate::{
    CancelFlycheck, ClearFlycheck, Editor, ExpandMacroRecursively, GoToParentModule,
    GotoDefinitionKind, OpenDocs, RunFlycheck,
    element::register_action,
    hover_links::HoverLink,
    lsp_ext::{find_rust_language_server_in_selection, is_rust_language},
};

pub fn apply_related_actions(editor: &Entity<Editor>, window: &mut Window, cx: &mut App) {
    let editor_ref = editor.read(cx);
    let rust_server_running = editor_ref.project().is_some_and(|project| {
        project
            .read(cx)
            .language_server_statuses(cx)
            .any(|(_, status)| is_rust_lsp_server(&status.name))
    });
    if !rust_server_running {
        return;
    }

    register_action(editor, window, cancel_flycheck_action);
    register_action(editor, window, run_flycheck_action);
    register_action(editor, window, clear_flycheck_action);

    if editor_ref
        .buffer()
        .read(cx)
        .all_buffers_iter()
        .filter_map(|buffer| buffer.read(cx).language())
        .any(|language| is_rust_language(language))
    {
        register_action(editor, window, go_to_parent_module);
        register_action(editor, window, expand_macro_recursively);
        register_action(editor, window, open_docs);
    }
}

pub fn go_to_parent_module(
    editor: &mut Editor,
    _: &GoToParentModule,
    window: &mut Window,
    cx: &mut Context<Editor>,
) {
    if editor.selections.count() == 0 {
        return;
    }
    let Some(project) = &editor.project else {
        return;
    };

    let Some((trigger_anchor, _, server_to_query, buffer)) =
        find_rust_language_server_in_selection(editor, cx)
    else {
        return;
    };

    let nav_entry = editor.navigation_entry(editor.selections.newest_anchor().head(), cx);

    let project = project.clone();
    let lsp_store = project.read(cx).lsp_store();
    let upstream_client = lsp_store.read(cx).upstream_client();
    cx.spawn_in(window, async move |editor, cx| {
        let location_links = if let Some((client, project_id)) = upstream_client {
            let buffer_id = buffer.read_with(cx, |buffer, _| buffer.remote_id());

            let request = proto::LspExtGoToParentModule {
                project_id,
                buffer_id: buffer_id.to_proto(),
                position: Some(serialize_anchor(&trigger_anchor)),
                server_id: server_to_query.to_proto(),
            };
            let response = client
                .request(request)
                .await
                .context("lsp ext go to parent module proto request")?;
            futures::future::join_all(
                response
                    .links
                    .into_iter()
                    .map(|link| location_link_from_proto(link, lsp_store.clone(), cx)),
            )
            .await
            .into_iter()
            .collect::<anyhow::Result<_>>()
            .context("go to parent module via collab")?
        } else {
            let buffer_snapshot = buffer.read_with(cx, |buffer, _| buffer.snapshot());
            let position = trigger_anchor.to_point_utf16(&buffer_snapshot);
            project
                .update(cx, |project, cx| {
                    project.request_lsp(
                        buffer,
                        project::LanguageServerToQuery::Other(server_to_query),
                        project::lsp_store::lsp_ext_command::GoToParentModule {
                            position,
                            server_id: server_to_query,
                        },
                        cx,
                    )
                })
                .await
                .context("go to parent module")?
        };

        editor
            .update_in(cx, |editor, window, cx| {
                editor.navigate_to_hover_links(
                    Some(GotoDefinitionKind::Declaration),
                    location_links.into_iter().map(HoverLink::Text).collect(),
                    nav_entry,
                    false,
                    window,
                    cx,
                )
            })?
            .await?;
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}

pub fn expand_macro_recursively(
    editor: &mut Editor,
    _: &ExpandMacroRecursively,
    window: &mut Window,
    cx: &mut Context<Editor>,
) {
    let Some(project) = &editor.project else {
        return;
    };
    let Some(workspace) = editor.workspace() else {
        return;
    };

    let Some((trigger_anchor, rust_language, server_to_query, buffer)) =
        find_rust_language_server_in_selection(editor, cx)
    else {
        return;
    };
    let project = project.clone();
    let upstream_client = project.read(cx).lsp_store().read(cx).upstream_client();
    cx.spawn_in(window, async move |_editor, cx| {
        let macro_expansion = if let Some((client, project_id)) = upstream_client {
            let buffer_id = buffer.update(cx, |buffer, _| buffer.remote_id());
            let request = proto::LspExtExpandMacro {
                project_id,
                buffer_id: buffer_id.to_proto(),
                position: Some(serialize_anchor(&trigger_anchor)),
                server_id: server_to_query.to_proto(),
            };
            let response = client
                .request(request)
                .await
                .context("lsp ext expand macro proto request")?;
            ExpandedMacro {
                name: response.name,
                expansion: response.expansion,
            }
        } else {
            let buffer_snapshot = buffer.read_with(cx, |buffer, _| buffer.snapshot());
            let position = trigger_anchor.to_point_utf16(&buffer_snapshot);
            project
                .update(cx, |project, cx| {
                    project.request_lsp(
                        buffer,
                        project::LanguageServerToQuery::Other(server_to_query),
                        ExpandMacro {
                            position,
                            server_id: server_to_query,
                        },
                        cx,
                    )
                })
                .await
                .context("expand macro")?
        };

        if macro_expansion.is_empty() {
            log::info!("Empty macro expansion for position {:?}", trigger_anchor);
            return Ok(());
        }

        let buffer = project
            .update(cx, |project, cx| {
                project.create_buffer(Some(rust_language), false, cx)
            })
            .await?;
        workspace.update_in(cx, |workspace, window, cx| {
            buffer.update(cx, |buffer, cx| {
                buffer.set_text(macro_expansion.expansion, cx);
                buffer.set_capability(Capability::ReadOnly, cx);
            });
            let multibuffer =
                cx.new(|cx| MultiBuffer::singleton(buffer, cx).with_title(macro_expansion.name));
            workspace.add_item_to_active_pane(
                Box::new(cx.new(|cx| {
                    let mut editor = Editor::for_multibuffer(multibuffer, None, window, cx);
                    editor.set_read_only(true);
                    editor
                })),
                None,
                true,
                window,
                cx,
            );
        })
    })
    .detach_and_log_err(cx);
}

pub fn open_docs(editor: &mut Editor, _: &OpenDocs, window: &mut Window, cx: &mut Context<Editor>) {
    if editor.selections.count() == 0 {
        return;
    }
    let Some(project) = &editor.project else {
        return;
    };
    let Some(workspace) = editor.workspace() else {
        return;
    };

    let Some((trigger_anchor, _, server_to_query, buffer)) =
        find_rust_language_server_in_selection(editor, cx)
    else {
        return;
    };

    let project = project.clone();
    let upstream_client = project.read(cx).lsp_store().read(cx).upstream_client();
    cx.spawn_in(window, async move |_editor, cx| {
        let docs_urls = if let Some((client, project_id)) = upstream_client {
            let buffer_id = buffer.read_with(cx, |buffer, _| buffer.remote_id());
            let request = proto::LspExtOpenDocs {
                project_id,
                buffer_id: buffer_id.to_proto(),
                position: Some(serialize_anchor(&trigger_anchor)),
                server_id: server_to_query.to_proto(),
            };
            let response = client
                .request(request)
                .await
                .context("lsp ext open docs proto request")?;
            DocsUrls {
                web: response.web,
                local: response.local,
            }
        } else {
            let buffer_snapshot = buffer.read_with(cx, |buffer, _| buffer.snapshot());
            let position = trigger_anchor.to_point_utf16(&buffer_snapshot);
            project
                .update(cx, |project, cx| {
                    project.request_lsp(
                        buffer,
                        project::LanguageServerToQuery::Other(server_to_query),
                        project::lsp_store::lsp_ext_command::OpenDocs {
                            position,
                            server_id: server_to_query,
                        },
                        cx,
                    )
                })
                .await
                .context("open docs")?
        };

        if docs_urls.is_empty() {
            log::debug!("Empty docs urls for position {:?}", trigger_anchor);
            return Ok(());
        }

        // Check if the local document exists, otherwise fallback to the online document.
        let url = if let Some(local_url) = docs_urls.local
            && let Ok(url) = Url::parse(&local_url)
            && url.scheme() == "file"
            && let Ok(path) = url.to_file_path()
            && cx
                .background_spawn(async move { fs::metadata(path).is_ok() })
                .await
        {
            Some(local_url)
        } else {
            docs_urls.web
        };

        workspace.update(cx, |_workspace, cx| {
            if let Some(url) = url {
                cx.open_url(&url);
            }
        });
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}

fn cancel_flycheck_action(
    editor: &mut Editor,
    _: &CancelFlycheck,
    _: &mut Window,
    cx: &mut Context<Editor>,
) {
    let Some(project) = &editor.project else {
        return;
    };
    let multibuffer_snapshot = editor
        .buffer
        .read_with(cx, |buffer, cx| buffer.snapshot(cx));
    let buffer_id = editor
        .selections
        .disjoint_anchors_arc()
        .iter()
        .find_map(|selection| {
            let buffer_id = multibuffer_snapshot
                .anchor_to_buffer_anchor(selection.start)?
                .0
                .buffer_id;
            let project = project.read(cx);
            let entry_id = project
                .buffer_for_id(buffer_id, cx)?
                .read(cx)
                .entry_id(cx)?;
            project.path_for_entry(entry_id, cx)
        });
    cancel_flycheck(project.clone(), buffer_id, cx).detach_and_log_err(cx);
}

fn run_flycheck_action(
    editor: &mut Editor,
    _: &RunFlycheck,
    _: &mut Window,
    cx: &mut Context<Editor>,
) {
    let Some(project) = &editor.project else {
        return;
    };
    let multibuffer_snapshot = editor
        .buffer
        .read_with(cx, |buffer, cx| buffer.snapshot(cx));
    let buffer_id = editor
        .selections
        .disjoint_anchors_arc()
        .iter()
        .find_map(|selection| {
            let buffer_id = multibuffer_snapshot
                .anchor_to_buffer_anchor(selection.head())?
                .0
                .buffer_id;
            let project = project.read(cx);
            let entry_id = project
                .buffer_for_id(buffer_id, cx)?
                .read(cx)
                .entry_id(cx)?;
            project.path_for_entry(entry_id, cx)
        });
    run_flycheck(project.clone(), buffer_id, cx).detach_and_log_err(cx);
}

fn clear_flycheck_action(
    editor: &mut Editor,
    _: &ClearFlycheck,
    _: &mut Window,
    cx: &mut Context<Editor>,
) {
    let Some(project) = &editor.project else {
        return;
    };
    let multibuffer_snapshot = editor
        .buffer
        .read_with(cx, |buffer, cx| buffer.snapshot(cx));
    let buffer_id = editor
        .selections
        .disjoint_anchors_arc()
        .iter()
        .find_map(|selection| {
            let buffer_id = multibuffer_snapshot
                .anchor_to_buffer_anchor(selection.head())?
                .0
                .buffer_id;
            let project = project.read(cx);
            let entry_id = project
                .buffer_for_id(buffer_id, cx)?
                .read(cx)
                .entry_id(cx)?;
            project.path_for_entry(entry_id, cx)
        });
    clear_flycheck(project.clone(), buffer_id, cx).detach_and_log_err(cx);
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, ops::Range, path::PathBuf, rc::Rc, sync::Arc};

    use futures::StreamExt as _;
    use gpui::{Action, AsyncApp, Entity, TestAppContext, VisualTestContext};
    use language::{
        ClientCommand, LspAdapter, LspAdapterDelegate, LspInstaller, Toolchain, rust_lang,
    };
    use lsp::{FakeLanguageServer, LanguageServerBinary, LanguageServerName};
    use project::{
        CodeAction, LspAction, Project, ProjectPath,
        lsp_store::lsp_ext_command::{
            DocsUrls, ExpandedMacro, LspExtExpandMacro, LspExtRunFlycheck, LspGoToParentModule,
            LspOpenDocs,
        },
    };
    use serde_json::{Value, json};
    use settings::{ConfiguredLanguageServer, LanguageSettingsContent};
    use text::Point;
    use util::{path, paths::PathStyle, rel_path::rel_path};
    use workspace::{MultiWorkspace, Workspace};

    use crate::{
        CancelFlycheck, ClearFlycheck, Editor, ExpandMacroRecursively, GoToParentModule, OpenDocs,
        RunFlycheck,
        code_lens::try_handle_client_command,
        editor_tests::{init_test, update_test_language_settings},
        lsp_ext::find_rust_language_server_in_selection,
    };

    const ROVER: &str = "rover";
    const RUST_ANALYZER: &str = "rust-analyzer";

    struct TestRustServerAdapter(LanguageServerName);

    impl LspInstaller for TestRustServerAdapter {
        type BinaryVersion = ();

        async fn check_if_user_installed(
            &self,
            _: &Arc<dyn LspAdapterDelegate>,
            _: Option<Toolchain>,
            _: &AsyncApp,
        ) -> Option<LanguageServerBinary> {
            Some(LanguageServerBinary {
                path: PathBuf::from("/test/rust-server"),
                arguments: Vec::new(),
                env: None,
            })
        }

        async fn fetch_latest_server_version(
            &self,
            _: &Arc<dyn LspAdapterDelegate>,
            _: bool,
            _: &mut AsyncApp,
        ) -> anyhow::Result<()> {
            anyhow::bail!("test server cannot be downloaded")
        }

        fn fetch_server_binary(
            &self,
            _: (),
            _: PathBuf,
            _: &Arc<dyn LspAdapterDelegate>,
            _: AsyncApp,
        ) -> impl Future<Output = anyhow::Result<LanguageServerBinary>> + use<> {
            async { anyhow::bail!("test server cannot be downloaded") }
        }

        async fn cached_server_binary(
            &self,
            _: PathBuf,
            _: &dyn LspAdapterDelegate,
            _: AsyncApp,
        ) -> Option<LanguageServerBinary> {
            None
        }
    }

    impl LspAdapter for TestRustServerAdapter {
        fn name(&self) -> LanguageServerName {
            self.0.clone()
        }

        fn client_command(
            &self,
            command: &str,
            arguments: &[Value],
            _: PathStyle,
        ) -> Option<ClientCommand> {
            match command {
                "rover.openExternalDoc" => Some(ClientCommand::OpenUrl(
                    arguments.first()?.as_str()?.to_owned(),
                )),
                "rover.triggerRefactoring" | "rover.configureCargoFeatures" => {
                    Some(ClientCommand::Custom {
                        command: command.to_owned(),
                        arguments: arguments.to_vec(),
                    })
                }
                _ => None,
            }
        }
    }

    struct RustEditor {
        workspace: Entity<Workspace>,
        editor: Entity<Editor>,
        servers: Vec<FakeLanguageServer>,
        cx: VisualTestContext,
    }

    async fn rust_editor(server_names: &[&'static str], cx: &mut TestAppContext) -> RustEditor {
        init_test(cx, |_| {});
        let configured_servers = server_names
            .iter()
            .map(|&name| ConfiguredLanguageServer::new(name))
            .collect::<Vec<_>>();
        update_test_language_settings(cx, &|settings| {
            settings.languages.0.insert(
                "Rust".into(),
                LanguageSettingsContent {
                    language_servers: Some(configured_servers.clone()),
                    ..LanguageSettingsContent::default()
                },
            );
        });

        let fs = project::FakeFs::new(cx.executor());
        fs.insert_tree(
            path!("/root"),
            json!({ "main.rs": "mod inner {\n    fn f() {}\n}\n" }),
        )
        .await;
        let project = Project::test(fs, [path!("/root").as_ref()], cx).await;
        let language_registry = project.read_with(cx, |project, _| project.languages().clone());
        language_registry.add(rust_lang());
        let server_receivers = server_names
            .iter()
            .map(|&name| {
                let name = LanguageServerName::new_static(name);
                language_registry.register_lsp_adapter(
                    "Rust".into(),
                    Arc::new(TestRustServerAdapter(name.clone())),
                );
                language_registry.register_fake_lsp_server(
                    name,
                    lsp::ServerCapabilities::default(),
                    None,
                )
            })
            .collect::<Vec<_>>();

        let window =
            cx.add_window(|window, cx| MultiWorkspace::test_new(project.clone(), window, cx));
        let workspace = window
            .read_with(cx, |multi_workspace, _| multi_workspace.workspace().clone())
            .unwrap();
        let mut cx = VisualTestContext::from_window(*window, cx);
        let worktree_id = project.read_with(&cx, |project, cx| {
            project.worktrees(cx).next().unwrap().read(cx).id()
        });
        let editor = workspace
            .update_in(&mut cx, |workspace, window, cx| {
                workspace.open_path(
                    ProjectPath {
                        worktree_id,
                        path: rel_path("main.rs").into(),
                    },
                    None,
                    true,
                    window,
                    cx,
                )
            })
            .await
            .unwrap()
            .downcast::<Editor>()
            .unwrap();

        let mut servers = Vec::new();
        for mut receiver in server_receivers {
            servers.push(receiver.next().await.unwrap());
        }
        editor.update(&mut cx, |_, cx| cx.notify());
        cx.run_until_parked();

        RustEditor {
            workspace,
            editor,
            servers,
            cx,
        }
    }

    fn rust_actions() -> [Box<dyn Action>; 6] {
        [
            Box::new(GoToParentModule),
            Box::new(ExpandMacroRecursively),
            Box::new(OpenDocs),
            Box::new(RunFlycheck),
            Box::new(CancelFlycheck),
            Box::new(ClearFlycheck),
        ]
    }

    fn assert_rust_actions_available(cx: &mut VisualTestContext, available: bool) {
        cx.update(|window, cx| {
            for action in rust_actions() {
                assert_eq!(
                    window.is_action_available(action.as_ref(), cx),
                    available,
                    "unexpected availability of {}",
                    action.name()
                );
            }
        });
    }

    fn move_cursor(editor: &Entity<Editor>, point: Point, cx: &mut VisualTestContext) {
        editor.update_in(cx, |editor, window, cx| {
            editor.change_selections(Default::default(), window, cx, |selections| {
                selections.select_ranges([point..point])
            });
        });
    }

    fn selection(editor: &Entity<Editor>, cx: &mut VisualTestContext) -> Range<Point> {
        editor.update(cx, |editor, cx| {
            let snapshot = editor.display_snapshot(cx);
            editor.selections.newest::<Point>(&snapshot).range()
        })
    }

    fn main_rs_uri() -> lsp::Uri {
        lsp::Uri::from_file_path(path!("/root/main.rs")).unwrap()
    }

    #[gpui::test]
    async fn test_rust_analyzer_ext_actions_registered_for_rover(cx: &mut TestAppContext) {
        let RustEditor { mut cx, .. } = rust_editor(&[ROVER], cx).await;
        assert_rust_actions_available(&mut cx, true);
    }

    #[gpui::test]
    async fn test_rust_analyzer_ext_actions_registered_for_rust_analyzer(cx: &mut TestAppContext) {
        let RustEditor { mut cx, .. } = rust_editor(&[RUST_ANALYZER], cx).await;
        assert_rust_actions_available(&mut cx, true);
    }

    #[gpui::test]
    async fn test_rust_analyzer_ext_actions_not_registered_for_other_servers(
        cx: &mut TestAppContext,
    ) {
        let RustEditor { mut cx, .. } = rust_editor(&["some-other-server"], cx).await;
        assert_rust_actions_available(&mut cx, false);
    }

    #[gpui::test]
    async fn test_rust_analyzer_ext_prefers_rover(cx: &mut TestAppContext) {
        let RustEditor {
            editor,
            servers,
            mut cx,
            ..
        } = rust_editor(&[RUST_ANALYZER, ROVER], cx).await;
        let rover_id = servers[1].server.server_id();
        let found = editor.update(&mut cx, |editor, cx| {
            find_rust_language_server_in_selection(editor, cx)
                .map(|(_, language, server_id, _)| (language.name(), server_id))
        });
        assert_eq!(found, Some(("Rust".into(), rover_id)));
    }

    #[gpui::test]
    async fn test_rust_analyzer_ext_go_to_parent_module_with_rover(cx: &mut TestAppContext) {
        let RustEditor {
            editor,
            servers,
            mut cx,
            ..
        } = rust_editor(&[ROVER], cx).await;
        move_cursor(&editor, Point::new(1, 7), &mut cx);

        let mut requests =
            servers[0].set_request_handler::<LspGoToParentModule, _, _>(|params, _| async move {
                assert_eq!(params.text_document.uri, main_rs_uri());
                assert_eq!(params.position, lsp::Position::new(1, 7));
                let range = lsp::Range::new(lsp::Position::new(0, 4), lsp::Position::new(0, 9));
                Ok(Some(vec![lsp::LocationLink {
                    origin_selection_range: None,
                    target_uri: main_rs_uri(),
                    target_range: range,
                    target_selection_range: range,
                }]))
            });
        cx.dispatch_action(GoToParentModule);
        requests.next().await.unwrap();
        cx.run_until_parked();

        assert_eq!(
            selection(&editor, &mut cx),
            Point::new(0, 4)..Point::new(0, 9)
        );
    }

    #[gpui::test]
    async fn test_rust_analyzer_ext_expand_macro_with_rover(cx: &mut TestAppContext) {
        let RustEditor {
            workspace,
            servers,
            mut cx,
            ..
        } = rust_editor(&[ROVER], cx).await;

        let mut requests =
            servers[0].set_request_handler::<LspExtExpandMacro, _, _>(|params, _| async move {
                assert_eq!(params.text_document.uri, main_rs_uri());
                Ok(Some(ExpandedMacro {
                    name: "inner".to_owned(),
                    expansion: "fn expanded() {}".to_owned(),
                }))
            });
        cx.dispatch_action(ExpandMacroRecursively);
        requests.next().await.unwrap();
        cx.run_until_parked();

        let expansion = workspace.update(&mut cx, |workspace, cx| {
            workspace
                .active_item_as::<Editor>(cx)
                .unwrap()
                .read(cx)
                .text(cx)
        });
        assert_eq!(expansion, "fn expanded() {}");
    }

    #[gpui::test]
    async fn test_rust_analyzer_ext_open_docs_with_rover(cx: &mut TestAppContext) {
        let RustEditor {
            servers, mut cx, ..
        } = rust_editor(&[ROVER], cx).await;

        let mut requests =
            servers[0].set_request_handler::<LspOpenDocs, _, _>(|params, _| async move {
                assert_eq!(params.text_document.uri, main_rs_uri());
                Ok(Some(DocsUrls {
                    web: Some("https://docs.rs/inner".to_owned()),
                    local: None,
                }))
            });
        cx.dispatch_action(OpenDocs);
        requests.next().await.unwrap();
        cx.run_until_parked();

        assert_eq!(cx.opened_url().as_deref(), Some("https://docs.rs/inner"));
    }

    #[gpui::test]
    async fn test_rust_analyzer_ext_run_flycheck_with_rover(cx: &mut TestAppContext) {
        let RustEditor {
            mut servers,
            mut cx,
            ..
        } = rust_editor(&[ROVER], cx).await;

        cx.dispatch_action(RunFlycheck);
        let params = servers[0].receive_notification::<LspExtRunFlycheck>().await;
        assert_eq!(params.text_document, None);
    }

    #[gpui::test]
    async fn test_rust_analyzer_ext_client_commands_with_rover(cx: &mut TestAppContext) {
        let RustEditor {
            workspace,
            editor,
            servers,
            mut cx,
        } = rust_editor(&[ROVER], cx).await;
        let server_id = servers[0].server.server_id();

        let received = Rc::new(RefCell::new(Vec::new()));
        cx.update(|_, cx| {
            let received = received.clone();
            Editor::register_custom_client_command(
                "rover.triggerRefactoring",
                move |action, arguments, _, _, _| {
                    received
                        .borrow_mut()
                        .push((action.server_id, arguments.to_vec()));
                },
                cx,
            );
        });

        let code_lens = |command: &str, arguments: Vec<Value>, cx: &mut VisualTestContext| {
            editor.update(cx, |editor, cx| {
                let buffer = editor.buffer().read(cx).as_singleton().unwrap();
                let start = buffer.read(cx).anchor_before(Point::new(0, 0));
                CodeAction {
                    server_id,
                    range: start..start,
                    lsp_action: LspAction::CodeLens(lsp::CodeLens {
                        range: lsp::Range::default(),
                        command: Some(lsp::Command {
                            title: command.to_owned(),
                            command: command.to_owned(),
                            arguments: Some(arguments),
                        }),
                        data: None,
                    }),
                    resolved: true,
                }
            })
        };
        let handle = |action: CodeAction, cx: &mut VisualTestContext| {
            editor.update_in(cx, |editor, window, cx| {
                try_handle_client_command(&action, editor, &workspace, window, cx)
            })
        };

        let refactoring_arguments = vec![json!({ "id": "extractFunction" })];
        let action = code_lens(
            "rover.triggerRefactoring",
            refactoring_arguments.clone(),
            &mut cx,
        );
        assert!(handle(action, &mut cx));
        assert_eq!(*received.borrow(), vec![(server_id, refactoring_arguments)]);

        let action = code_lens("rover.configureCargoFeatures", Vec::new(), &mut cx);
        assert!(
            !handle(action, &mut cx),
            "custom commands without a registered handler fall through to the server"
        );

        let action = code_lens(
            "rover.openExternalDoc",
            vec![json!("https://docs.rs/serde")],
            &mut cx,
        );
        assert!(handle(action, &mut cx));
        assert_eq!(cx.opened_url().as_deref(), Some("https://docs.rs/serde"));

        let action = code_lens("rover.toggleCargoFeature", Vec::new(), &mut cx);
        assert!(!handle(action, &mut cx));
        assert_eq!(received.borrow().len(), 1);
    }
}
