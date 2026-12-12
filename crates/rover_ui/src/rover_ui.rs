//! GPUI surfaces for the Rover Rust language server.

pub mod actions;
pub mod banners;
pub mod cargo_panel;
pub mod client;
pub mod editor_actions;
pub mod linter_status;
pub mod macro_expansion;
pub(crate) mod modal_utils;
pub mod new_crate_modal;
pub mod new_project_modal;
pub mod protocol;
pub mod refactoring;
pub mod repl_panel;
pub mod ssr_modal;

pub use client::RoverClient;

use editor::Editor;
use gpui::{Action, App};
use workspace::Workspace;

use crate::{
    actions::{
        ChangeSignature, ExtractFunction, ExtractStructFields, ExtractTrait, GenerateConstructor,
        GenerateGetter, GenerateSetter, ImplementMembers, Inline, IntroduceConstant,
        IntroduceParameter, IntroduceVariable, MoveFiles, MoveItems,
    },
    protocol::{RefactoringKind, TRIGGER_REFACTORING_COMMAND},
    refactoring::invoke_refactoring,
};

/// Registers the Rover panels, modals, refactorings and editor actions.
pub fn init(cx: &mut App) {
    cargo_panel::init(cx);
    repl_panel::init(cx);
    linter_status::init(cx);
    macro_expansion::init(cx);
    new_crate_modal::init(cx);
    new_project_modal::init(cx);
    ssr_modal::init(cx);
    editor_actions::init(cx);
    refactoring::suggested_refactoring::init(cx);

    cx.observe_new(|workspace: &mut Workspace, _, _| {
        register_refactoring_actions(workspace);
    })
    .detach();

    Editor::register_custom_client_command(
        TRIGGER_REFACTORING_COMMAND,
        refactoring::trigger_refactoring_command,
        cx,
    );
}

fn register_refactoring_actions(workspace: &mut Workspace) {
    fn bind<A: Action>(workspace: &mut Workspace, kind: RefactoringKind) {
        workspace.register_action(move |workspace, _: &A, window, cx| {
            invoke_refactoring(kind, workspace, window, cx)
        });
    }

    bind::<ChangeSignature>(workspace, RefactoringKind::ChangeSignature);
    bind::<ExtractFunction>(workspace, RefactoringKind::ExtractFunction);
    bind::<Inline>(workspace, RefactoringKind::Inline);
    bind::<MoveItems>(workspace, RefactoringKind::MoveItems);
    bind::<MoveFiles>(workspace, RefactoringKind::MoveFiles);
    bind::<ExtractTrait>(workspace, RefactoringKind::ExtractTrait);
    bind::<ExtractStructFields>(workspace, RefactoringKind::ExtractStructFields);
    bind::<GenerateConstructor>(workspace, RefactoringKind::GenerateConstructor);
    bind::<GenerateGetter>(workspace, RefactoringKind::GenerateGetter);
    bind::<GenerateSetter>(workspace, RefactoringKind::GenerateSetter);
    bind::<ImplementMembers>(workspace, RefactoringKind::ImplementMembers);
    bind::<IntroduceVariable>(workspace, RefactoringKind::IntroduceVariable);
    bind::<IntroduceConstant>(workspace, RefactoringKind::IntroduceConstant);
    bind::<IntroduceParameter>(workspace, RefactoringKind::IntroduceParameter);
}

/// End-to-end tests against a fake language server. They need a `test-support` feature that
/// enables `test-support` on `gpui`, `project`, `workspace`, `editor`, `language`, `lsp` and
/// `settings` dev-dependencies, which `Cargo.toml` does not declare yet.
#[cfg(all(test, feature = "test-support"))]
mod tests {
    use std::{
        marker::PhantomData,
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    use editor::Editor;
    use futures::{
        StreamExt as _,
        channel::mpsc::{UnboundedReceiver, unbounded},
    };
    use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
    use language::{FakeLspAdapter, Language, LanguageConfig, LanguageMatcher};
    use lsp::{FakeLanguageServer, Position, Range, TextDocumentIdentifier, Uri};
    use project::{CodeAction, FakeFs, LspAction, Project, ProjectPath};
    use serde::{Serialize, de::DeserializeOwned};
    use serde_json::json;
    use settings::SettingsStore;
    use text::Point;
    use util::{path, rel_path::rel_path};
    use workspace::{AppState, MultiWorkspace, ToolbarItemEvent, ToolbarItemLocation, Workspace};

    use crate::{
        actions::{ChangeSignature, ShowSingleStepMacroExpansion, ToggleCargoPanel},
        banners::RoverNotificationBanner,
        cargo_panel::{CargoNode, CargoPanel},
        macro_expansion::{ExpansionMode, MacroExpansionModal},
        protocol::{
            self, BannerInfo, BannerKind, BannerStateParams, CargoFeature,
            CargoModifyFeaturesParams, CargoModifyFeaturesResult, CargoPackage, CargoProject,
            CargoProjectStatus, CargoProjectStatusKind, CargoWorkspaceResult, ChangeSignatureData,
            ChangeSignatureParameter, ExpandMacroParams, ExtractFunctionData,
            ExtractFunctionParameter, FeatureState, FunctionVisibility, MacroExpansion, MacroKind,
            RefactoringApplyParams, RefactoringApplyResult, RefactoringApplyStatus,
            RefactoringKind, RefactoringPrepareData, RefactoringPrepareParams,
            RefactoringPrepareResult, RefactoringUserInput, RefactoringValidateParams,
            RefactoringValidateResult, RoverNotification, RoverRequest,
            TRIGGER_REFACTORING_COMMAND,
        },
        refactoring::{
            change_signature_modal::{ChangeSignatureModal, VALIDATION_DEBOUNCE},
            extract_function_modal::ExtractFunctionModal,
            trigger_refactoring_command,
        },
    };

    const MAIN_RS: &str =
        "fn main() {\n    let x = compute(1);\n}\n\nfn compute(a: i32) -> i32 {\n    a + 1\n}\n";

    /// A `rover/*` request as seen by the fake language server.
    struct ServerRequest<R>(PhantomData<R>);

    impl<R> lsp::request::Request for ServerRequest<R>
    where
        R: RoverRequest + 'static,
        R::Params: DeserializeOwned + Sync,
        R::Result: Serialize + Sync,
    {
        type Params = R::Params;
        type Result = R::Result;
        const METHOD: &'static str = R::METHOD;
    }

    /// A `rover/*` notification as seen by the fake language server.
    struct ServerNotification<N>(PhantomData<N>);

    impl<N> lsp::notification::Notification for ServerNotification<N>
    where
        N: RoverNotification + 'static,
        N::Params: Sync,
    {
        type Params = N::Params;
        const METHOD: &'static str = N::METHOD;
    }

    /// Answers every request `R` with `respond`, forwarding the received params to the returned
    /// channel.
    fn handle<R>(
        server: &FakeLanguageServer,
        respond: impl Fn(&R::Params) -> R::Result + Send + 'static,
    ) -> UnboundedReceiver<R::Params>
    where
        R: RoverRequest + 'static,
        R::Params: DeserializeOwned + Sync + Clone,
        R::Result: Serialize + Sync,
    {
        let (tx, rx) = unbounded();
        server.set_request_handler::<ServerRequest<R>, _, _>(move |params, _| {
            let result = respond(&params);
            tx.unbounded_send(params).ok();
            async move { Ok(result) }
        });
        rx
    }

    struct RoverTest {
        workspace: Entity<Workspace>,
        editor: Entity<Editor>,
        server: FakeLanguageServer,
        cx: VisualTestContext,
    }

    impl RoverTest {
        async fn new(cx: &mut TestAppContext) -> Self {
            cx.update(|cx| {
                let settings = SettingsStore::test(cx);
                cx.set_global(settings);
                AppState::test(cx);
                release_channel::init(semver::Version::new(0, 0, 0), cx);
                editor::init(cx);
                crate::init(cx);
            });

            let fs = FakeFs::new(cx.executor());
            fs.insert_tree(
                path!("/root"),
                json!({ "Cargo.toml": "[package]\nname = \"demo\"\n", "src": { "main.rs": MAIN_RS } }),
            )
            .await;
            let project = Project::test(fs, [path!("/root").as_ref()], cx).await;
            let languages = project.read_with(cx, |project, _| project.languages().clone());
            languages.add(Arc::new(Language::new(
                LanguageConfig {
                    name: "Rust".into(),
                    matcher: Arc::new(LanguageMatcher {
                        path_suffixes: vec!["rs".into()],
                        ..LanguageMatcher::default()
                    }),
                    ..LanguageConfig::default()
                },
                None,
            )));
            let mut servers = languages.register_fake_lsp(
                "Rust",
                FakeLspAdapter {
                    name: "rover",
                    ..FakeLspAdapter::default()
                },
            );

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
                            path: rel_path("src/main.rs").into(),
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
            let server = servers.next().await.unwrap();
            cx.run_until_parked();

            Self {
                workspace,
                editor,
                server,
                cx,
            }
        }

        fn document() -> TextDocumentIdentifier {
            TextDocumentIdentifier::new(Uri::from_file_path(path!("/root/src/main.rs")).unwrap())
        }

        fn move_cursor(&mut self, point: Point) {
            self.editor.update_in(&mut self.cx, |editor, window, cx| {
                editor.change_selections(Default::default(), window, cx, |selections| {
                    selections.select_ranges([point..point])
                });
            });
        }

        fn active_modal<V: workspace::ModalView>(&mut self) -> Option<Entity<V>> {
            self.workspace
                .read_with(&self.cx, |workspace, cx| workspace.active_modal::<V>(cx))
        }

        fn replace_focused_text(&mut self, text: &str) {
            self.cx.dispatch_action(editor::actions::SelectAll);
            self.cx.simulate_input(text);
        }
    }

    fn cargo_project(feature_state: FeatureState) -> CargoProject {
        CargoProject {
            manifest_path: path!("/root/Cargo.toml").to_string(),
            presentable_name: "demo".to_string(),
            status: CargoProjectStatus {
                kind: CargoProjectStatusKind::UpToDate,
                reason: None,
            },
            root_package: Some(CargoPackage {
                id: "demo 0.1.0".to_string(),
                name: "demo".to_string(),
                manifest_path: path!("/root/Cargo.toml").to_string(),
                targets: Vec::new(),
                features: vec![CargoFeature {
                    name: "serde".to_string(),
                    state: feature_state,
                    deps: Vec::new(),
                }],
            }),
            workspace_members: Vec::new(),
        }
    }

    #[gpui::test]
    async fn test_cargo_panel_toggles_feature(cx: &mut TestAppContext) {
        let RoverTest {
            workspace,
            server,
            mut cx,
            ..
        } = RoverTest::new(cx).await;

        let state = Arc::new(Mutex::new(FeatureState::Disabled));
        let mut workspace_requests = handle::<protocol::CargoWorkspace>(&server, {
            let state = state.clone();
            move |_| CargoWorkspaceResult {
                projects: vec![cargo_project(*state.lock().unwrap())],
            }
        });
        let mut modify_requests = handle::<protocol::CargoModifyFeatures>(&server, {
            let state = state.clone();
            move |params: &CargoModifyFeaturesParams| {
                *state.lock().unwrap() = params.state;
                CargoModifyFeaturesResult { applied: true }
            }
        });

        let panel = cx
            .update(|window, cx| CargoPanel::load(workspace.downgrade(), window.to_async(cx)))
            .await
            .unwrap();
        workspace.update_in(&mut cx, |workspace, window, cx| {
            workspace.add_panel(panel.clone(), window, cx)
        });
        workspace_requests.next().await.unwrap();
        cx.run_until_parked();
        cx.dispatch_action(ToggleCargoPanel);
        cx.run_until_parked();
        assert_eq!(
            panel.read_with(&cx, |panel, _| panel.tree().projects().to_vec()),
            [cargo_project(FeatureState::Disabled)]
        );

        cx.dispatch_action(crate::actions::ExpandAllCargoNodes);
        let feature_ix = panel.read_with(&cx, |panel, _| {
            panel
                .tree()
                .entries()
                .iter()
                .position(|entry| matches!(entry.node, CargoNode::Feature { .. }))
                .expect("the expanded tree shows the feature")
        });
        cx.dispatch_action(menu::SelectFirst);
        for _ in 0..feature_ix {
            cx.dispatch_action(menu::SelectNext);
        }
        cx.dispatch_action(menu::Confirm);

        assert_eq!(
            modify_requests.next().await.unwrap(),
            CargoModifyFeaturesParams {
                manifest_path: path!("/root/Cargo.toml").to_string(),
                package_id: "demo 0.1.0".to_string(),
                features: vec!["serde".to_string()],
                state: FeatureState::Enabled,
            }
        );
        workspace_requests.next().await.unwrap();
        cx.run_until_parked();
        assert_eq!(
            panel.read_with(&cx, |panel, _| panel.tree().projects().to_vec()),
            [cargo_project(FeatureState::Enabled)]
        );
    }

    fn change_signature_data() -> ChangeSignatureData {
        ChangeSignatureData {
            name: "compute".to_string(),
            visibility: String::new(),
            allows_visibility_change: true,
            visibility_hints: Vec::new(),
            return_type: "i32".to_string(),
            is_async: false,
            is_unsafe: false,
            parameters: vec![ChangeSignatureParameter {
                old_index: Some(0),
                pattern: "a".to_string(),
                ty: "i32".to_string(),
                default_value: String::new(),
            }],
            signature_preview: "fn compute(a: i32) -> i32".to_string(),
        }
    }

    fn applied() -> RefactoringApplyResult {
        RefactoringApplyResult {
            status: RefactoringApplyStatus::Applied,
            next_step: None,
            conflicts: Vec::new(),
            next_selection: None,
            linked_edit_ranges: Vec::new(),
            error: None,
        }
    }

    fn valid(preview: &str) -> RefactoringValidateResult {
        RefactoringValidateResult {
            valid: true,
            error: None,
            signature_preview: Some(preview.to_string()),
            warning: None,
        }
    }

    #[gpui::test]
    async fn test_change_signature_flow(cx: &mut TestAppContext) {
        let mut test = RoverTest::new(cx).await;
        let mut prepare_requests = handle::<protocol::RefactoringPrepare>(&test.server, |_| {
            RefactoringPrepareResult::Ready {
                session_id: "change-signature".to_string(),
                data: RefactoringPrepareData::ChangeSignature(change_signature_data()),
            }
        });
        let mut validate_requests = handle::<protocol::RefactoringValidate>(&test.server, |_| {
            valid("fn evaluate(a: i32) -> i32")
        });
        let mut apply_requests = handle::<protocol::RefactoringApply>(&test.server, |_| applied());

        test.move_cursor(Point::new(4, 5));
        test.cx.dispatch_action(ChangeSignature);
        assert_eq!(
            prepare_requests.next().await.unwrap(),
            RefactoringPrepareParams {
                kind: RefactoringKind::ChangeSignature,
                text_document: RoverTest::document(),
                selection: Range::new(Position::new(4, 5), Position::new(4, 5)),
                file_uris: Vec::new(),
            }
        );
        test.cx.run_until_parked();
        let modal = test
            .active_modal::<ChangeSignatureModal>()
            .expect("the change signature modal is open");
        assert_eq!(
            modal.read_with(&test.cx, |modal, _| modal.form().name.clone()),
            "compute"
        );

        test.replace_focused_text("evaluate");
        test.cx.executor().advance_clock(VALIDATION_DEBOUNCE);
        let mut expected_input = change_signature_data().unchanged_input();
        expected_input.name = "evaluate".to_string();
        assert_eq!(
            validate_requests.next().await.unwrap(),
            RefactoringValidateParams {
                session_id: "change-signature".to_string(),
                input: RefactoringUserInput::ChangeSignature(expected_input.clone()),
            }
        );
        test.cx.run_until_parked();
        assert!(modal.read_with(&test.cx, |modal, _| modal.validation().can_submit()));

        test.cx.dispatch_action(menu::Confirm);
        assert_eq!(
            apply_requests.next().await.unwrap(),
            RefactoringApplyParams {
                session_id: "change-signature".to_string(),
                input: RefactoringUserInput::ChangeSignature(expected_input),
                force_ignore_conflicts: false,
            }
        );
        test.cx.run_until_parked();
        assert!(test.active_modal::<ChangeSignatureModal>().is_none());
    }

    #[gpui::test]
    async fn test_extract_function_flow_from_code_lens(cx: &mut TestAppContext) {
        let mut test = RoverTest::new(cx).await;
        let data = ExtractFunctionData {
            suggested_name: "add_one".to_string(),
            visibility: FunctionVisibility::Private,
            parameters: vec![ExtractFunctionParameter {
                id: 0,
                name: "a".to_string(),
                ty: Some("i32".to_string()),
                selected: true,
                is_mutable: false,
            }],
            signature_preview: "fn add_one(a: i32) -> i32".to_string(),
        };
        let mut prepare_requests = handle::<protocol::RefactoringPrepare>(&test.server, {
            let data = data.clone();
            move |_| RefactoringPrepareResult::Ready {
                session_id: "extract-function".to_string(),
                data: RefactoringPrepareData::ExtractFunction(data.clone()),
            }
        });
        let mut validate_requests = handle::<protocol::RefactoringValidate>(&test.server, |_| {
            valid("fn increment(a: i32) -> i32")
        });
        let mut apply_requests = handle::<protocol::RefactoringApply>(&test.server, |_| applied());

        let server_id = test.server.server.server_id();
        test.editor.update_in(&mut test.cx, |editor, window, cx| {
            let buffer = editor.buffer().read(cx).as_singleton().unwrap();
            let range = buffer.read_with(cx, |buffer, _| {
                buffer.anchor_before(Point::new(5, 4))..buffer.anchor_after(Point::new(5, 9))
            });
            let action = CodeAction {
                server_id,
                range,
                lsp_action: LspAction::CodeLens(lsp::CodeLens {
                    range: Range::default(),
                    command: Some(lsp::Command {
                        title: "Extract Function".to_string(),
                        command: TRIGGER_REFACTORING_COMMAND.to_string(),
                        arguments: None,
                    }),
                    data: None,
                }),
                resolved: true,
            };
            trigger_refactoring_command(
                &action,
                &[json!({ "kind": "extractFunction" })],
                editor,
                window,
                cx,
            );
        });
        assert_eq!(
            prepare_requests.next().await.unwrap(),
            RefactoringPrepareParams {
                kind: RefactoringKind::ExtractFunction,
                text_document: RoverTest::document(),
                selection: Range::new(Position::new(5, 4), Position::new(5, 9)),
                file_uris: Vec::new(),
            }
        );
        test.cx.run_until_parked();
        let modal = test
            .active_modal::<ExtractFunctionModal>()
            .expect("the extract function modal is open");
        let initial = validate_requests.next().await.unwrap();
        assert_eq!(initial.session_id, "extract-function");
        let RefactoringUserInput::ExtractFunction(input) = initial.input else {
            panic!("expected extract function input, got {:?}", initial.input);
        };
        assert_eq!(input.name, "add_one");

        test.replace_focused_text("increment");
        test.cx.executor().advance_clock(VALIDATION_DEBOUNCE);
        let expected_input = protocol::ExtractFunctionInput {
            name: "increment".to_string(),
            visibility: FunctionVisibility::Private,
            parameters: data.parameters.clone(),
        };
        assert_eq!(
            validate_requests.next().await.unwrap().input,
            RefactoringUserInput::ExtractFunction(expected_input.clone())
        );
        test.cx.run_until_parked();
        assert!(modal.read_with(&test.cx, |modal, _| modal.validation().can_submit()));

        test.cx.dispatch_action(menu::Confirm);
        assert_eq!(
            apply_requests.next().await.unwrap(),
            RefactoringApplyParams {
                session_id: "extract-function".to_string(),
                input: RefactoringUserInput::ExtractFunction(expected_input),
                force_ignore_conflicts: false,
            }
        );
        test.cx.run_until_parked();
        assert!(test.active_modal::<ExtractFunctionModal>().is_none());
    }

    #[gpui::test]
    async fn test_single_step_macro_expansion(cx: &mut TestAppContext) {
        let mut test = RoverTest::new(cx).await;
        let mut expand_requests =
            handle::<protocol::ExpandMacro>(&test.server, |params: &ExpandMacroParams| {
                let step = params.step.unwrap_or_default();
                Some(MacroExpansion {
                    title: "vec!".to_string(),
                    macro_name: "vec".to_string(),
                    macro_kind: MacroKind::MacroCall,
                    expansion: format!("step {step}"),
                    can_expand_further: step < 2,
                    error: None,
                })
            });

        test.move_cursor(Point::new(1, 14));
        test.cx.dispatch_action(ShowSingleStepMacroExpansion);
        assert_eq!(
            expand_requests.next().await.unwrap(),
            ExpandMacroParams {
                text_document: RoverTest::document(),
                position: Position::new(1, 14),
                recursive: false,
                step: Some(1),
            }
        );
        test.cx.run_until_parked();
        let modal = test
            .active_modal::<MacroExpansionModal>()
            .expect("the macro expansion modal is open");
        modal.read_with(&test.cx, |modal, _| {
            let state = modal.state();
            assert_eq!(state.mode, ExpansionMode::SingleStep(1));
            assert_eq!(state.expansion.expansion, "step 1");
            assert!(state.can_expand_next_step());
            assert_eq!(state.next_step(), Some(ExpansionMode::SingleStep(2)));
        });
    }

    #[gpui::test]
    async fn test_notification_banner_follows_banner_state(cx: &mut TestAppContext) {
        let RoverTest {
            workspace,
            server,
            mut cx,
            ..
        } = RoverTest::new(cx).await;

        let banner = workspace.update_in(&mut cx, |workspace, window, cx| {
            let banner = cx.new(|cx| RoverNotificationBanner::new(workspace, cx));
            workspace.active_pane().update(cx, |pane, cx| {
                pane.toolbar().update(cx, |toolbar, cx| {
                    toolbar.add_item(banner.clone(), window, cx)
                })
            });
            banner
        });
        let (locations_tx, mut locations) = unbounded();
        cx.update(|_, cx| {
            cx.subscribe(&banner, move |_, event: &ToolbarItemEvent, _| {
                let ToolbarItemEvent::ChangeLocation(location) = event;
                locations_tx.unbounded_send(*location).ok();
            })
            .detach()
        });

        let notify = |banners: Vec<BannerInfo>| {
            server
                .notify::<ServerNotification<protocol::BannerState>>(BannerStateParams { banners })
        };
        notify(vec![BannerInfo {
            kind: BannerKind::NoRustToolchain,
            uri: None,
            message: "No Rust toolchain configured".to_string(),
        }]);
        assert_eq!(
            locations.next().await.unwrap(),
            ToolbarItemLocation::Secondary
        );

        notify(vec![BannerInfo {
            kind: BannerKind::FileNotInCargoProject,
            uri: Some(Uri::from_file_path(PathBuf::from(path!("/root/src/other.rs"))).unwrap()),
            message: "File does not belong to any known Cargo project".to_string(),
        }]);
        assert_eq!(locations.next().await.unwrap(), ToolbarItemLocation::Hidden);

        notify(Vec::new());
        assert_eq!(locations.next().await.unwrap(), ToolbarItemLocation::Hidden);
    }
}
