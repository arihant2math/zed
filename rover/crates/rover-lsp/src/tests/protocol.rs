//! The custom protocol over in-memory JSON-RPC: the `rover/*` requests and notifications, the
//! TOML document scoping and the configuration schema.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;

use lsp_types as lsp;
use parking_lot::Mutex;
use rover_base::cancel::CancellationToken;
use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_db::edit::{FileSystemEdit, WorkspaceEdit};
use rover_db::{DbSnapshot, RoverDb};
use rover_ide::framework::{FilePosition, FileRange};
use rover_ide::runconfig::nextest::TestRunner;
use rover_syntax::text_edit::TextEdit;
use rustc_hash::FxHashMap;
use serde_json::{Value, json};

use super::{MAIN_RS, TestClient, initialize_params, position_params, range};
use crate::config::{self, ExternalLinterOptions, InitializationOptions, LinterTool};
use crate::convert;
use crate::handlers::console::{
    Communication, ConsoleLaunch, ConsoleLaunchError, FinishedExecution,
};
use crate::handlers::creation::{rust_file_name, validate_crate};
use crate::handlers::refactoring::{change_signature_preview, check_input};
use crate::handlers::{
    CargoLens, CargoLensKind, EngineHooks, ExpressionTypeEntry, NoEngine, PlaygroundCode,
    RefactoringChange, RefactoringRun, RefactoringRunOutcome, SourceChange,
};
use crate::protocol::{
    Banner, BannerKind, CargoProjectsChanged, CargoProjectsChangedParams, CargoRunTargetParams,
    CargoRunnableArgs, ChangeSignatureInput, ChangeSignatureParameter, ChooserCandidate,
    ConsoleOutputParams, ConsoleStream, ConsoleVariable, CreateCrateResult, ExecutionFinished,
    ExpressionChooserData, ExpressionChooserInput, ExpressionChooserStep, FeatureState,
    InstallCargoGenerateResult, LinterStatusParams, MemberChooserData, MemberChooserInput,
    NewParameterValue, NewProjectParams, PasteKind, PasteMode, RefactoringKind,
    RefactoringPrepareData, RefactoringUserInput, Runnable, RunnableArgs, SuggestedParameter,
    SuggestedRefactoringKind, SuggestedRefactoringParams, ToggleCargoFeatureArgs,
};
use crate::sandbox::Sandbox;
use crate::server::Notifier;
use crate::state::{LinterTracker, SuggestedRefactoring};
use crate::transport::{Message, error_code};

const CARGO_TOML: &str = "file:///rover-lsp-test/Cargo.toml";
const PYPROJECT_TOML: &str = "file:///rover-lsp-test/pyproject.toml";
const MANIFEST: &str = "/rover-lsp-test/Cargo.toml";

fn selection(start: u32, end: u32) -> Value {
    json!({ "start": { "line": 0, "character": start }, "end": { "line": 0, "character": end } })
}

fn insertion(file_id: FileId, offset: u32, text: &str) -> WorkspaceEdit {
    let mut edit = WorkspaceEdit::new();
    edit.add_text_edit(file_id, TextEdit::insert(TextSize::new(offset), text))
        .unwrap();
    edit
}

/// The two candidates of the first step of the scripted Introduce Variable.
fn target_step() -> RefactoringPrepareData {
    RefactoringPrepareData::ExpressionChooser(ExpressionChooserData {
        step: ExpressionChooserStep::TargetExpression,
        title: "Expressions".into(),
        candidates: vec![
            ChooserCandidate::new(0, "1 + 2"),
            ChooserCandidate::new(1, "foo(1 + 2)"),
        ],
    })
}

fn occurrences_step() -> RefactoringPrepareData {
    RefactoringPrepareData::ExpressionChooser(ExpressionChooserData {
        step: ExpressionChooserStep::Occurrences,
        title: "Multiple occurrences found".into(),
        candidates: vec![
            ChooserCandidate::new(0, "Replace this occurrence only"),
            ChooserCandidate::new(1, "Replace all 2 occurrences"),
        ],
    })
}

#[derive(Default)]
struct ProtocolHooks {
    flychecks: AtomicUsize,
    linter_options: Mutex<Vec<ExternalLinterOptions>>,
    toggled: Mutex<Vec<ToggleCargoFeatureArgs>>,
    modified: Mutex<Vec<(String, Vec<String>, FeatureState)>>,
    executed: Mutex<Vec<(String, Option<String>, bool)>>,
    completed: Mutex<Vec<(String, String, TextSize)>>,
    evcxr: Mutex<Option<ConsoleLaunch>>,
    steps: Mutex<Vec<String>>,
}

impl EngineHooks for ProtocolHooks {
    fn initialized(
        &self,
        _db: &Arc<RoverDb>,
        _roots: &[VfsPath],
        _options: Option<&Value>,
        notifier: &Notifier,
    ) {
        notifier.notify::<CargoProjectsChanged>(CargoProjectsChangedParams { project_count: 2 });
    }

    fn hover(
        &self,
        _db: &DbSnapshot<'_>,
        _position: FilePosition,
    ) -> Option<crate::handlers::HoverResult> {
        Some(crate::handlers::HoverResult {
            range: None,
            markdown: "hover".into(),
        })
    }

    fn diagnostics(
        &self,
        _db: &DbSnapshot<'_>,
        _file_id: FileId,
    ) -> Vec<rover_ide::framework::Annotation> {
        vec![rover_ide::framework::Annotation::new(
            range(0, 1),
            rover_ide::framework::HighlightSeverity::Warning,
            Some("checked".into()),
        )]
    }

    fn flycheck(
        &self,
        _db: &Arc<RoverDb>,
        _file_id: Option<FileId>,
        _options: &ExternalLinterOptions,
        _cancel: &CancellationToken,
    ) -> Option<FxHashMap<lsp::Url, Vec<lsp::Diagnostic>>> {
        thread::sleep(Duration::from_millis(3));
        self.flychecks.fetch_add(1, Ordering::SeqCst);
        Some(FxHashMap::default())
    }

    fn configure_linter(&self, _db: &Arc<RoverDb>, options: &ExternalLinterOptions) {
        self.linter_options.lock().push(options.clone());
    }

    fn cargo_lenses(&self, _db: &DbSnapshot<'_>, _file_id: FileId) -> Vec<CargoLens> {
        let lens = |start, end, kind| CargoLens {
            range: range(start, end),
            manifest_path: MANIFEST.into(),
            package_id: "app 0.1.0".into(),
            kind,
        };
        vec![
            lens(0, 1, CargoLensKind::ConfigureFeatures),
            lens(
                2,
                3,
                CargoLensKind::Feature {
                    name: "std".into(),
                    enabled: true,
                    toggleable: true,
                },
            ),
            lens(
                4,
                5,
                CargoLensKind::Feature {
                    name: "serde".into(),
                    enabled: false,
                    toggleable: false,
                },
            ),
            lens(
                6,
                7,
                CargoLensKind::Docs {
                    url: "https://docs.rs/serde/%5E1".into(),
                },
            ),
        ]
    }

    fn toggle_cargo_feature(&self, _db: &Arc<RoverDb>, args: &ToggleCargoFeatureArgs) -> bool {
        self.toggled.lock().push(args.clone());
        true
    }

    fn refresh_cargo(&self, _db: &Arc<RoverDb>, _manifest_path: Option<&str>) -> bool {
        true
    }

    fn attach_cargo_project(&self, _db: &Arc<RoverDb>, manifest_path: &str) -> Result<(), String> {
        if manifest_path.ends_with("Cargo.toml") {
            Ok(())
        } else {
            Err("not a Cargo.toml".into())
        }
    }

    fn detach_cargo_project(&self, _db: &Arc<RoverDb>, manifest_path: &str) -> bool {
        manifest_path == MANIFEST
    }

    fn modify_features(
        &self,
        _db: &Arc<RoverDb>,
        _manifest_path: &str,
        package_id: &str,
        features: &[String],
        state: FeatureState,
    ) -> bool {
        self.modified
            .lock()
            .push((package_id.to_owned(), features.to_vec(), state));
        true
    }

    fn run_target(&self, _db: &DbSnapshot<'_>, params: &CargoRunTargetParams) -> Option<Runnable> {
        Some(Runnable {
            label: format!("run {}", params.target_name),
            location: None,
            args: RunnableArgs::Cargo(CargoRunnableArgs {
                environment: Default::default(),
                cwd: "/rover-lsp-test".into(),
                override_cargo: None,
                workspace_root: None,
                cargo_args: vec![
                    "run".into(),
                    "--package".into(),
                    params.package_name.clone(),
                    "--bin".into(),
                    params.target_name.clone(),
                ],
                executable_args: Vec::new(),
            }),
        })
    }

    fn configure_toolchain(
        &self,
        _db: &Arc<RoverDb>,
        toolchain_path: Option<&str>,
        _stdlib: Option<&str>,
    ) -> Result<(), String> {
        match toolchain_path {
            Some("/opt/rust/bin") => Ok(()),
            _ => Err("Invalid toolchain location".into()),
        }
    }

    fn banners(&self, _db: &DbSnapshot<'_>, open_files: &[FileId]) -> Vec<Banner> {
        if open_files.is_empty() {
            return Vec::new();
        }
        vec![Banner {
            kind: BannerKind::NoCargoProjects,
            uri: None,
            message: BannerKind::NoCargoProjects.message().into(),
        }]
    }

    fn expression_types(
        &self,
        _db: &DbSnapshot<'_>,
        position: FilePosition,
        _selection: Option<TextRange>,
    ) -> Vec<ExpressionTypeEntry> {
        vec![ExpressionTypeEntry {
            range: TextRange::new(position.offset, position.offset + TextSize::new(3)),
            ty: "String".into(),
            coerced_ty: Some("&str".into()),
            deref_ty: Some("str".into()),
        }]
    }

    fn smart_enter(&self, _sandbox: &Sandbox, position: FilePosition) -> Option<SourceChange> {
        let edit = insertion(position.file_id, u32::from(position.offset), ";");
        Some(SourceChange {
            edit,
            selection: Some(FileRange {
                file_id: position.file_id,
                range: TextRange::empty(position.offset + TextSize::new(1)),
            }),
        })
    }

    fn paste_transform(
        &self,
        _sandbox: &Sandbox,
        range: FileRange,
        pasted_text: &str,
        mode: PasteMode,
    ) -> Option<(SourceChange, PasteKind)> {
        if mode == PasteMode::AutoImport || !pasted_text.starts_with('{') {
            return None;
        }
        let edit = insertion(
            range.file_id,
            u32::from(range.range.start()),
            "struct Root {}\n",
        );
        Some((
            SourceChange {
                edit,
                selection: None,
            },
            PasteKind::JsonToStruct,
        ))
    }

    fn playground_code(&self, db: &DbSnapshot<'_>, selection: FileRange) -> Option<PlaygroundCode> {
        let text = db.file_text(selection.file_id)?;
        Some(PlaygroundCode {
            text: if selection.range.is_empty() {
                text.to_string()
            } else {
                text[std::ops::Range::<usize>::from(selection.range)].to_owned()
            },
            has_selection: !selection.range.is_empty(),
            channel: "stable".into(),
            edition: "2021".into(),
        })
    }

    fn share_in_playground(
        &self,
        _db: &Arc<RoverDb>,
        _selection: FileRange,
    ) -> Result<String, String> {
        Ok("https://play.rust-lang.org/?version=stable&edition=2021&gist=42".into())
    }

    fn attach_module(
        &self,
        sandbox: &Sandbox,
        directory: &VfsPath,
        name: &str,
    ) -> Result<WorkspaceEdit, String> {
        let owner = sandbox
            .db()
            .vfs()
            .file_id(&directory.join("main.rs"))
            .ok_or("no owning module")?;
        Ok(insertion(owner, 0, &format!("mod {name};\n")))
    }

    fn create_crate(
        &self,
        _db: &Arc<RoverDb>,
        parent: &VfsPath,
        name: &str,
        _binary: bool,
    ) -> CreateCrateResult {
        CreateCrateResult {
            valid: true,
            error: None,
            created_manifest_uri: Some(
                convert::url(&parent.join(name).join("Cargo.toml")).unwrap(),
            ),
        }
    }

    fn create_new_project(&self, params: &NewProjectParams) -> Result<String, String> {
        Ok(format!("{}/{}", params.parent_dir, params.project_name))
    }

    fn install_cargo_generate(&self, _toolchain_path: Option<&str>) -> InstallCargoGenerateResult {
        InstallCargoGenerateResult {
            success: false,
            stderr: Some("error: could not compile `cargo-generate`".into()),
        }
    }

    fn run_refactoring(
        &self,
        sandbox: &Sandbox,
        run: &RefactoringRun<'_>,
    ) -> RefactoringRunOutcome {
        self.steps
            .lock()
            .push(format!("{:?}/{}", run.kind, run.answers.len()));
        let file_id = run.selection.file_id;
        let done = || {
            RefactoringRunOutcome::Done(RefactoringChange {
                edit: insertion(file_id, 0, "let x = 1;\n"),
                selection: Some(FileRange {
                    file_id,
                    range: range(4, 5),
                }),
                linked_ranges: vec![
                    FileRange {
                        file_id,
                        range: range(4, 5),
                    },
                    FileRange {
                        file_id,
                        range: range(18, 19),
                    },
                ],
            })
        };
        assert!(sandbox.db().file_text(file_id).is_some());
        match run.kind {
            RefactoringKind::IntroduceVariable => match run.answers {
                [] => RefactoringRunOutcome::NeedsInput(target_step()),
                [RefactoringUserInput::ExpressionChooser(target)] if target.selected == 0 => {
                    RefactoringRunOutcome::Failed("Cannot extract this expression".into())
                }
                [_] => RefactoringRunOutcome::NeedsInput(occurrences_step()),
                [_, _] => done(),
                _ => RefactoringRunOutcome::Failed("too many answers".into()),
            },
            RefactoringKind::GenerateConstructor => match run.answers {
                [] => RefactoringRunOutcome::NeedsInput(RefactoringPrepareData::MemberChooser(
                    MemberChooserData {
                        title: "Choose fields".into(),
                        parent_name: "Foo".into(),
                        parent_icon_kind: None,
                        allow_empty_selection: false,
                        members: Vec::new(),
                    },
                )),
                _ if run.ignore_conflicts => done(),
                _ => RefactoringRunOutcome::Conflicts(vec![
                    "Function `foo` is private and will become inaccessible from `bar.rs`".into(),
                ]),
            },
            RefactoringKind::ImplementMembers => done(),
            _ => RefactoringRunOutcome::NotApplicable(format!(
                "{:?} is not available here",
                run.kind
            )),
        }
    }

    fn suggested_refactoring(
        &self,
        db: &DbSnapshot<'_>,
        file_id: FileId,
        old_text: &str,
    ) -> Option<SuggestedRefactoring> {
        let text = db.file_text(file_id)?;
        if !text.contains("fn renamed") {
            return None;
        }
        assert!(!old_text.contains("fn renamed()") || text.as_ref() != old_text);
        Some(SuggestedRefactoring {
            kind: SuggestedRefactoringKind::Rename,
            range: FileRange {
                file_id,
                range: range(3, 10),
            },
            label: "Rename usages of 'original' to 'renamed'".into(),
            old_signature: "fn original()".into(),
            new_signature: "fn renamed()".into(),
            new_parameters: vec![SuggestedParameter {
                name: "x".into(),
                ty: "i32".into(),
            }],
        })
    }

    fn apply_suggested_refactoring(
        &self,
        sandbox: &Sandbox,
        refactoring: &SuggestedRefactoring,
        values: &[NewParameterValue],
    ) -> Result<WorkspaceEdit, String> {
        assert!(sandbox.db().file_text(refactoring.range.file_id).is_some());
        let value = values.first().ok_or("no value for `x`")?;
        Ok(insertion(
            refactoring.range.file_id,
            0,
            &format!("// renamed({})\n", value.expression),
        ))
    }

    fn console_launch(
        &self,
        _db: &Arc<RoverDb>,
        _manifest_path: Option<&str>,
    ) -> Result<ConsoleLaunch, ConsoleLaunchError> {
        self.evcxr
            .lock()
            .clone()
            .ok_or(ConsoleLaunchError::EvcxrNotInstalled)
    }

    fn console_executed(
        &self,
        _db: &Arc<RoverDb>,
        session_id: &str,
        command: Option<&str>,
        success: bool,
    ) {
        self.executed
            .lock()
            .push((session_id.to_owned(), command.map(str::to_owned), success));
    }

    fn console_variables(&self, _db: &DbSnapshot<'_>, _session_id: &str) -> Vec<ConsoleVariable> {
        vec![ConsoleVariable {
            name: "x".into(),
            kind: "variable".into(),
            detail: "x: i32".into(),
            type_text: "i32".into(),
            children: Vec::new(),
        }]
    }

    fn console_complete(
        &self,
        _sandbox: &Sandbox,
        session_id: &str,
        code: &str,
        offset: TextSize,
    ) -> Option<lsp::CompletionList> {
        self.completed
            .lock()
            .push((session_id.to_owned(), code.to_owned(), offset));
        Some(lsp::CompletionList {
            is_incomplete: true,
            items: vec![lsp::CompletionItem::new_simple("x".into(), "i32".into())],
        })
    }
}

fn client(hooks: &Arc<ProtocolHooks>) -> TestClient {
    TestClient::initialized(hooks.clone())
}

/// Answers the next `workspace/applyEdit` and returns its edit.
fn apply_edit(client: &mut TestClient, applied: bool) -> Value {
    let request = client.client_request("workspace/applyEdit");
    client.reply(request.id, json!({ "applied": applied }));
    request.params["edit"].clone()
}

// Configuration

#[test]
fn config_schema_describes_the_initialization_options() {
    let schema = config::schema();
    assert_eq!(schema["type"], "object");
    let properties = schema["properties"].as_object().unwrap();
    let mut names: Vec<&str> = properties.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "cargo",
            "cfgOptions",
            "codeVision",
            "experiments",
            "explicitPathToStdlib",
            "externalLinter",
            "inlayHints",
            "linkedProjects",
            "organizeImports",
            "procMacros",
            "runnables",
            "rustfmt",
            "testRunner",
            "toolchainPath",
        ]
    );
    assert_eq!(
        properties["runnables"]["properties"]["profile"]["type"],
        json!(["string", "null"])
    );
    let linter = &properties["externalLinter"]["properties"];
    assert_eq!(linter["tool"]["enum"], json!(["cargoCheck", "clippy"]));
    assert_eq!(linter["runOnTheFly"]["default"], true);
    assert_eq!(linter["maxDurationMs"]["default"], 3000);
    assert_eq!(
        properties["procMacros"]["properties"]["attributes"]["default"],
        true
    );
    assert_eq!(
        properties["codeVision"]["properties"]["referencesSlow"]["default"],
        false
    );
    assert_eq!(
        properties["toolchainPath"]["type"],
        json!(["string", "null"])
    );
    let cargo = &properties["cargo"]["properties"];
    assert_eq!(cargo["features"]["default"], "default");
    assert_eq!(cargo["autoReload"]["default"], true);

    let options: InitializationOptions = serde_json::from_value(json!({
        "externalLinter": {
            "tool": "clippy",
            "runOnTheFly": true,
            "channel": "nightly",
            "additionalArguments": "-- -W clippy::pedantic",
            "envs": { "RUSTFLAGS": "-Dwarnings" }
        },
        "procMacros": { "enable": false },
        "cfgOptions": ["feature=\"x\""],
        "organizeImports": { "largeFileThreshold": 800 },
        "testRunner": "nextest",
        "experiments": { "org.rust.cargo.features.settings.gutter": true }
    }))
    .unwrap();
    assert_eq!(options.external_linter.tool, LinterTool::Clippy);
    assert!(options.external_linter.run_on_the_fly);
    assert_eq!(options.external_linter.max_duration_ms, 3000);
    assert_eq!(options.external_linter.envs["RUSTFLAGS"], "-Dwarnings");
    assert!(!options.proc_macros.enable && options.proc_macros.attributes);
    assert_eq!(
        options.experimental_features(),
        [
            ("org.rust.macros.proc", false),
            ("org.rust.macros.proc.attr", true),
            ("org.rust.cargo.features.settings.gutter", true),
        ]
    );
    assert_eq!(options.cfg_options, ["feature=\"x\""]);
    assert_eq!(options.organize_imports.large_file_threshold, 800);
    assert_eq!(
        properties["organizeImports"]["properties"]["largeFileThreshold"]["default"],
        5000
    );
    assert_eq!(options.test_runner, TestRunner::Nextest);
    assert_eq!(properties["testRunner"]["default"], "cargo");
    assert_eq!(
        InitializationOptions::parse(Some(&json!({ "externalLinter": 1 }))),
        InitializationOptions::default()
    );
}

#[test]
fn only_cargo_and_toolchain_toml_files_are_analyzed() {
    for (path, analyzed) in [
        ("/w/Cargo.toml", true),
        ("/w/member/Cargo.toml", true),
        ("/w/.cargo/config.toml", true),
        ("/w/rust-toolchain.toml", true),
        ("/w/rustfmt.toml", true),
        ("/w/config.toml", false),
        ("/w/pyproject.toml", false),
        ("/w/Cargo.lock", true),
    ] {
        let path = VfsPath::new_local(path);
        let language_id = path.name().ends_with(".toml").then_some("toml");
        assert_eq!(
            !config::is_ignored_document(&path, language_id),
            analyzed,
            "{path}"
        );
    }
    assert!(!config::is_ignored_document(
        &VfsPath::new_local("/w/src/main.rs"),
        Some("rust")
    ));
}

#[test]
fn unrelated_toml_documents_get_empty_answers() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    client.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": { "uri": PYPROJECT_TOML, "languageId": "toml", "version": 1, "text": "[project]\n" }
        }),
    );
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": PYPROJECT_TOML, "version": 2 },
            "contentChanges": [{ "text": "[tool.black]\n" }]
        }),
    );
    for method in ["textDocument/hover", "textDocument/definition"] {
        assert_eq!(
            client.result(method, position_params(PYPROJECT_TOML, 0, 1)),
            Value::Null
        );
    }
    assert_eq!(
        client.result(
            "textDocument/semanticTokens/full",
            json!({ "textDocument": { "uri": PYPROJECT_TOML } })
        ),
        Value::Null
    );
    client.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": PYPROJECT_TOML } }),
    );

    client.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": { "uri": CARGO_TOML, "languageId": "toml", "version": 1, "text": "[package]\n" }
        }),
    );
    let diagnostics = client.diagnostics(CARGO_TOML, 1);
    assert_eq!(diagnostics[0]["message"], "checked");
    let published_for_pyproject = client.pending.iter().any(|message| {
        matches!(
            message,
            Message::Notification(notification)
                if notification.method == "textDocument/publishDiagnostics"
                    && notification.params["uri"] == PYPROJECT_TOML
        )
    });
    assert!(!published_for_pyproject);
    assert_eq!(
        client.result("textDocument/hover", position_params(CARGO_TOML, 0, 1))["contents"]["value"],
        "hover"
    );
    assert!(client.shutdown());
}

// Semantic tokens

#[test]
fn semantic_token_legend_follows_the_zed_rules() {
    let legend = convert::semantic_tokens_legend();
    let types: Vec<&str> = legend.token_types.iter().map(|it| it.as_str()).collect();
    assert_eq!(types, convert::TOKEN_TYPES);
    for name in [
        "variable",
        "parameter",
        "selfKeyword",
        "property",
        "const",
        "constParameter",
        "static",
        "function",
        "method",
        "macro",
        "procMacro",
        "lifetime",
        "typeParameter",
        "builtinType",
        "struct",
        "union",
        "enum",
        "interface",
        "typeAlias",
        "enumMember",
        "namespace",
        "keyword",
        "attribute",
        "builtinAttribute",
        "escapeSequence",
        "invalidEscapeSequence",
        "formatSpecifier",
        "comment",
        "unsafeCode",
        "cfgDisabled",
        "generatedItem",
    ] {
        assert!(types.contains(&name), "missing token type {name}");
    }
    let modifiers: Vec<&str> = legend
        .token_modifiers
        .iter()
        .map(|it| it.as_str())
        .collect();
    assert_eq!(modifiers, convert::TOKEN_MODIFIERS);
    for (color, token_type, token_modifiers) in [
        (RsColor::Variable, "variable", &[][..]),
        (RsColor::MutBinding, "variable", &["mutable"][..]),
        (RsColor::MutParameter, "parameter", &["mutable"]),
        (RsColor::SelfParameter, "selfKeyword", &[]),
        (RsColor::Constant, "const", &["constant"]),
        (RsColor::ConstParameter, "constParameter", &["constant"]),
        (RsColor::MutStatic, "static", &["mutable"]),
        (RsColor::Function, "function", &["declaration"]),
        (RsColor::FunctionCall, "function", &[]),
        (RsColor::AssocFunction, "method", &["static", "declaration"]),
        (RsColor::AssocFunctionCall, "method", &["static"]),
        (RsColor::PrimitiveType, "builtinType", &[]),
        (RsColor::Trait, "interface", &[]),
        (RsColor::EnumVariant, "enumMember", &[]),
        (RsColor::Crate, "namespace", &["crateRoot"]),
        (RsColor::KeywordUnsafe, "keyword", &["unsafe"]),
        (RsColor::InvalidStringEscape, "invalidEscapeSequence", &[]),
        (RsColor::FormatParameter, "formatSpecifier", &[]),
        (RsColor::DocComment, "comment", &["documentation"]),
        (RsColor::DocLink, "comment", &["documentation", "docLink"]),
        (RsColor::UnsafeCode, "unsafeCode", &["unsafe"]),
        (RsColor::CfgDisabledCode, "cfgDisabled", &["inactive"]),
        (RsColor::GeneratedItem, "generatedItem", &["macro"]),
    ] {
        assert_eq!(
            convert::semantic_token(color),
            (token_type, token_modifiers),
            "{color:?}"
        );
    }
    for color in RsColor::ALL {
        let (token_type, token_modifiers) = convert::semantic_token(color);
        assert!(types.contains(&token_type), "{color:?}");
        assert!(token_modifiers.iter().all(|it| modifiers.contains(it)));
    }
}

// Cargo manifests and commands

#[test]
fn cargo_manifests_get_feature_and_docs_lenses() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    client.notify(
        "textDocument/didOpen",
        json!({
            "textDocument": { "uri": CARGO_TOML, "languageId": "toml", "version": 1, "text": "[features]\nstd = []\nserde = []\n" }
        }),
    );
    let lenses = client.result(
        "textDocument/codeLens",
        json!({ "textDocument": { "uri": CARGO_TOML } }),
    );
    let commands: Vec<Value> = lenses
        .as_array()
        .unwrap()
        .iter()
        .map(|lens| lens["command"].clone())
        .collect();
    assert_eq!(
        commands,
        [
            json!({
                "title": "Configure features",
                "command": "rover.configureCargoFeatures",
                "arguments": [{ "manifestPath": MANIFEST, "packageId": "app 0.1.0" }]
            }),
            json!({
                "title": "[✓] std",
                "command": "rover.toggleCargoFeature",
                "arguments": [{ "manifestPath": MANIFEST, "packageId": "app 0.1.0", "feature": "std" }]
            }),
            json!({ "title": "[ ] serde", "command": "" }),
            json!({
                "title": "Docs",
                "command": "rover.openExternalDoc",
                "arguments": ["https://docs.rs/serde/%5E1"]
            }),
        ]
    );

    let toggle = commands[1].clone();
    assert_eq!(
        client.result(
            "workspace/executeCommand",
            json!({ "command": toggle["command"], "arguments": toggle["arguments"] })
        ),
        json!(true)
    );
    assert_eq!(
        *hooks.toggled.lock(),
        [ToggleCargoFeatureArgs {
            manifest_path: MANIFEST.into(),
            package_id: "app 0.1.0".into(),
            feature: "std".into(),
        }]
    );
    assert_eq!(
        client.result(
            "workspace/executeCommand",
            json!({ "command": "rover.refreshCargo", "arguments": [] })
        ),
        json!(true)
    );
    assert_eq!(
        client.error_code(
            "workspace/executeCommand",
            json!({ "command": "rover.toggleCargoFeature", "arguments": [] })
        ),
        error_code::INVALID_PARAMS
    );
    assert_eq!(
        client.error_code(
            "workspace/executeCommand",
            json!({ "command": "rover.unknown" })
        ),
        error_code::INVALID_PARAMS
    );
    assert!(client.shutdown());
}

#[test]
fn cargo_requests() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    assert_eq!(
        client.notification("rover/cargoProjectsChanged"),
        json!({ "projectCount": 2 })
    );
    assert_eq!(
        client.result("rover/cargo/refresh", json!({ "manifestPath": MANIFEST })),
        json!({ "started": true })
    );
    assert_eq!(
        client.result("rover/cargo/attach", json!({ "manifestPath": MANIFEST })),
        json!({ "attached": true })
    );
    assert_eq!(
        client.result(
            "rover/cargo/attach",
            json!({ "manifestPath": "/w/Cargo.lock" })
        ),
        json!({ "attached": false, "error": "not a Cargo.toml" })
    );
    assert_eq!(
        client.result("rover/cargo/detach", json!({ "manifestPath": MANIFEST })),
        json!({ "detached": true })
    );
    assert_eq!(
        client.result(
            "rover/cargo/modifyFeatures",
            json!({
                "manifestPath": MANIFEST,
                "packageId": "app 0.1.0",
                "features": [],
                "state": "disabled"
            })
        ),
        json!({ "applied": true })
    );
    assert_eq!(
        *hooks.modified.lock(),
        [("app 0.1.0".to_owned(), Vec::new(), FeatureState::Disabled)]
    );
    assert_eq!(
        client.result(
            "rover/cargo/runTarget",
            json!({
                "manifestPath": MANIFEST,
                "packageName": "app",
                "targetName": "app",
                "targetKind": "bin"
            })
        ),
        json!({
            "label": "run app",
            "kind": "cargo",
            "args": {
                "cwd": "/rover-lsp-test",
                "overrideCargo": null,
                "cargoArgs": ["run", "--package", "app", "--bin", "app"],
                "executableArgs": []
            }
        })
    );
    assert_eq!(
        client.result(
            "rover/toolchain/configure",
            json!({ "toolchainPath": "/opt/rust/bin" })
        ),
        json!({ "valid": true })
    );
    assert_eq!(
        client.result(
            "rover/toolchain/configure",
            json!({ "explicitPathToStdlib": "/nowhere" })
        ),
        json!({ "valid": false, "error": "Invalid toolchain location" })
    );
    assert_eq!(
        client.result("rover/cargo/workspace", json!({})),
        json!({ "projects": [] })
    );
    assert!(client.shutdown());
}

#[test]
fn banners_follow_the_open_documents() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    client.open(MAIN_RS, "fn main() {}\n");
    assert_eq!(
        client.notification("rover/bannerState"),
        json!({ "banners": [{ "kind": "noCargoProjects", "message": "No Cargo projects found." }] })
    );
    client.notify(
        "textDocument/didClose",
        json!({ "textDocument": { "uri": MAIN_RS } }),
    );
    assert_eq!(
        client.notification("rover/bannerState"),
        json!({ "banners": [] })
    );
    assert!(client.shutdown());
}

// External linter

#[test]
fn slow_linter_runs_are_reported_after_five_in_a_row() {
    let mut tracker = LinterTracker::new(ExternalLinterOptions {
        max_duration_ms: 100,
        ..ExternalLinterOptions::default()
    });
    for _ in 0..4 {
        tracker.report_duration(200);
        assert!(!tracker.is_slow());
    }
    tracker.report_duration(200);
    assert!(tracker.is_slow());
    tracker.report_duration(50);
    assert!(!tracker.is_slow());
    for _ in 0..4 {
        tracker.report_duration(101);
    }
    assert!(!tracker.is_slow());
    tracker.report_duration(101);
    assert!(tracker.is_slow());
    tracker.report_duration(100);
    assert!(!tracker.is_slow());
    assert_eq!(tracker.status().last_duration_ms, Some(100));
}

#[test]
fn linter_status_configuration_and_flycheck_progress() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = TestClient::start(hooks.clone());
    let mut params = initialize_params();
    params["capabilities"]["window"] = json!({ "workDoneProgress": true });
    params["initializationOptions"] = json!({
        "externalLinter": { "tool": "clippy", "runOnTheFly": true, "maxDurationMs": 0 }
    });
    client.result("initialize", params);
    client.notify("initialized", json!({}));
    assert_eq!(
        client.linter_status(false),
        json!({ "tool": "clippy", "runOnTheFly": true, "inProgress": false, "slowRunWarning": false })
    );
    assert_eq!(
        client.result("rover/linter/status", json!({})),
        json!({ "tool": "clippy", "runOnTheFly": true, "inProgress": false })
    );
    client.open(MAIN_RS, "fn main() {}\n");

    for run in 1..=5 {
        client.notify(
            "textDocument/didSave",
            json!({ "textDocument": { "uri": MAIN_RS } }),
        );
        let create = client.client_request("window/workDoneProgress/create");
        assert_eq!(create.params, json!({ "token": "rust-analyzer/flycheck" }));
        client.reply(create.id, Value::Null);
        let begin = client.notification("$/progress");
        assert_eq!(begin["token"], "rust-analyzer/flycheck");
        assert_eq!(begin["value"]["kind"], "begin");
        assert_eq!(begin["value"]["title"], "Clippy");
        client.linter_status(true);
        let finished = client.linter_status(false);
        let end = client.notification("$/progress");
        assert_eq!(end["value"]["kind"], "end");
        assert!(finished["lastDurationMs"].as_u64().unwrap() >= 3);
        assert_eq!(finished["slowRunWarning"], run == 5, "run {run}");
    }
    assert_eq!(hooks.flychecks.load(Ordering::SeqCst), 5);

    assert_eq!(
        client.result(
            "rover/linter/configure",
            json!({ "tool": "cargoCheck", "runOnTheFly": false })
        ),
        json!({ "tool": "cargoCheck", "runOnTheFly": false })
    );
    let status = client.linter_status(false);
    assert_eq!(status["tool"], "cargoCheck");
    assert_eq!(status["runOnTheFly"], false);
    let configured = hooks.linter_options.lock().last().cloned().unwrap();
    assert_eq!(configured.tool, LinterTool::CargoCheck);
    assert!(!configured.run_on_the_fly);
    assert!(client.shutdown());
}

// Editing actions

#[test]
fn expression_type_smart_enter_paste_and_playground() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    client.open(MAIN_RS, "fn main() { foo() }\n");

    assert_eq!(
        client.result(
            "rover/expressionType",
            json!({ "textDocument": { "uri": MAIN_RS }, "position": { "line": 0, "character": 12 } })
        ),
        json!({
            "expressions": [{
                "range": { "start": { "line": 0, "character": 12 }, "end": { "line": 0, "character": 15 } },
                "text": "foo",
                "ty": "String",
                "coercedTy": "&str",
                "derefTy": "str"
            }]
        })
    );

    let id = client.send_request(
        "rover/smartEnter",
        json!({ "textDocument": { "uri": MAIN_RS }, "position": { "line": 0, "character": 17 } }),
    );
    let edit = apply_edit(&mut client, true);
    assert_eq!(edit["documentChanges"][0]["edits"][0]["newText"], ";");
    assert_eq!(
        client.response(&id).into_result().unwrap(),
        json!({ "applied": true, "position": { "line": 0, "character": 18 } })
    );

    let paste = |text: &str, mode: &str| {
        json!({
            "textDocument": { "uri": MAIN_RS },
            "range": selection(0, 0),
            "pastedText": text,
            "mode": mode
        })
    };
    let id = client.send_request("rover/pasteTransform", paste("{\"a\": 1}", "jsonToStruct"));
    let edit = apply_edit(&mut client, true);
    assert_eq!(
        edit["documentChanges"][0]["edits"][0]["newText"],
        "struct Root {}\n"
    );
    assert_eq!(
        client.response(&id).into_result().unwrap(),
        json!({ "applied": true, "kind": "jsonToStruct" })
    );
    assert_eq!(
        client.result("rover/pasteTransform", paste("foo", "autoImport")),
        json!({ "applied": false })
    );

    assert_eq!(
        client.result(
            "rover/shareInPlayground",
            json!({ "textDocument": { "uri": MAIN_RS }, "selection": selection(3, 7), "execute": false })
        ),
        json!({ "codePreview": "main", "hasSelection": true, "channel": "stable", "edition": "2021" })
    );
    assert_eq!(
        client.result(
            "rover/shareInPlayground",
            json!({ "textDocument": { "uri": MAIN_RS }, "execute": true })
        ),
        json!({ "url": "https://play.rust-lang.org/?version=stable&edition=2021&gist=42" })
    );
    assert!(client.shutdown());
}

// Files, crates and projects

#[test]
fn file_and_crate_creation() {
    assert_eq!(rust_file_name("foo", true), Ok("foo.rs".into()));
    assert_eq!(rust_file_name(" foo.rs ", false), Ok("foo.rs".into()));
    assert!(rust_file_name("", false).is_err());
    assert!(rust_file_name("a/b", false).is_err());
    assert_eq!(
        rust_file_name("my-file", true),
        Err("`my-file` is not a valid module name".into())
    );
    assert!(rust_file_name("my-file", false).is_ok());
    let temp = std::env::temp_dir();
    let parent = VfsPath::new_local(temp.to_str().unwrap());
    assert!(validate_crate(&parent, "", true).is_err());
    assert!(validate_crate(&parent, "1abc", true).is_err());
    assert!(validate_crate(&VfsPath::new_local("/nowhere/at/all"), "abc", true).is_err());

    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    client.open(MAIN_RS, "fn main() {}\n");
    let directory = "file:///rover-lsp-test/src";
    let id = client.send_request(
        "rover/createFile",
        json!({ "directoryUri": directory, "name": "util", "attachToModule": true }),
    );
    let edit = apply_edit(&mut client, true);
    assert_eq!(
        edit["documentChanges"],
        json!([
            {
                "textDocument": { "uri": MAIN_RS, "version": null },
                "edits": [{
                    "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
                    "newText": "mod util;\n"
                }]
            },
            { "kind": "create", "uri": "file:///rover-lsp-test/src/util.rs" }
        ])
    );
    assert_eq!(
        client.response(&id).into_result().unwrap(),
        json!({ "createdUri": "file:///rover-lsp-test/src/util.rs" })
    );
    assert_eq!(
        client.result(
            "rover/createFile",
            json!({ "directoryUri": directory, "name": "main.rs", "attachToModule": false })
        ),
        json!({ "validationError": "File `main.rs` already exists" })
    );
    assert_eq!(
        client.result(
            "rover/createFile",
            json!({ "directoryUri": directory, "name": "", "attachToModule": false })
        ),
        json!({ "validationError": "File name can't be empty" })
    );

    let parent_uri = convert::url(&parent).unwrap();
    let crate_name = format!("rover_lsp_test_crate_{}", std::process::id());
    assert_eq!(
        client.result(
            "rover/createCrate",
            json!({ "parentDirectoryUri": parent_uri, "crateName": crate_name, "binary": true, "validateOnly": true })
        ),
        json!({ "valid": true })
    );
    let invalid = client.result(
        "rover/createCrate",
        json!({ "parentDirectoryUri": parent_uri, "crateName": "1abc", "binary": true, "validateOnly": true }),
    );
    assert_eq!(invalid["valid"], false);
    assert!(invalid["error"].is_string());
    let created = client.result(
        "rover/createCrate",
        json!({ "parentDirectoryUri": parent_uri, "crateName": crate_name, "binary": false, "validateOnly": false }),
    );
    assert_eq!(created["valid"], true);
    assert!(
        created["createdManifestUri"]
            .as_str()
            .unwrap()
            .ends_with(&format!("{crate_name}/Cargo.toml"))
    );
    assert!(client.shutdown());
}

#[test]
fn new_project_requests() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    let templates = client.result("rover/newProject/templates", json!({}));
    let ids: Vec<&str> = templates["templates"]
        .as_array()
        .unwrap()
        .iter()
        .map(|it| it["id"].as_str().unwrap())
        .collect();
    assert_eq!(ids, ["bin", "lib", "proc-macro", "wasm-pack"]);
    assert_eq!(templates["templates"][0]["kind"], "generic");
    assert_eq!(templates["templates"][0]["isDefault"], true);
    assert_eq!(templates["templates"][0]["url"], Value::Null);
    assert_eq!(templates["templates"][2]["kind"], "custom");
    assert!(
        templates["templates"][2]["url"]
            .as_str()
            .unwrap()
            .starts_with("https://github.com/")
    );
    assert_eq!(templates["cargoGenerateInstalled"], false);

    let temp = std::env::temp_dir();
    let parent = temp.to_str().unwrap();
    let params = |name: &str, template: &str| json!({ "parentDir": parent, "projectName": name, "templateId": template });
    let name = format!("rover_lsp_new_project_{}", std::process::id());
    assert_eq!(
        client.result("rover/newProject/validate", params(&name, "bin")),
        json!({ "valid": true, "needInstallCargoGenerate": false })
    );
    assert_eq!(
        client.result("rover/newProject/validate", params(&name, "proc-macro")),
        json!({
            "valid": false,
            "error": "cargo-generate is needed to create a project from a custom template",
            "needInstallCargoGenerate": true
        })
    );
    assert_eq!(
        client.result("rover/newProject/validate", params("", "bin"))["valid"],
        false
    );
    assert_eq!(
        client.result("rover/newProject/validate", params(&name, "custom"))["error"],
        "Template URL is empty"
    );
    assert_eq!(
        client.result("rover/newProject/validate", params(&name, "nope"))["error"],
        "Unknown template `nope`"
    );
    assert_eq!(
        client.result("rover/newProject/create", params(&name, "lib")),
        json!({ "createdPath": format!("{parent}/{name}") })
    );
    assert_eq!(
        client.error_code("rover/newProject/create", params("", "lib")),
        error_code::REQUEST_FAILED
    );
    assert_eq!(
        client.result("rover/newProject/installCargoGenerate", json!({})),
        json!({ "success": false, "stderr": "error: could not compile `cargo-generate`" })
    );
    assert!(client.shutdown());
}

// Refactorings

fn prepare(client: &mut TestClient, kind: &str) -> Value {
    client.result(
        "rover/refactoring/prepare",
        json!({
            "kind": kind,
            "textDocument": { "uri": MAIN_RS },
            "selection": selection(16, 21)
        }),
    )
}

#[test]
fn every_refactoring_kind_is_prepared_through_the_engine() {
    let mut client = TestClient::initialized(Arc::new(NoEngine));
    client.open(MAIN_RS, "fn main() { foo(1 + 2); }\n");
    for kind in [
        "changeSignature",
        "extractFunction",
        "inline",
        "moveItems",
        "moveFiles",
        "extractTrait",
        "extractStructFields",
        "generateConstructor",
        "generateGetter",
        "generateSetter",
        "implementMembers",
        "introduceVariable",
        "introduceConstant",
        "introduceParameter",
    ] {
        assert_eq!(
            prepare(&mut client, kind),
            json!({ "error": "The refactoring is not available here" }),
            "{kind}"
        );
    }
    assert_eq!(
        client.error_code(
            "rover/refactoring/prepare",
            json!({ "kind": "rename", "textDocument": { "uri": MAIN_RS }, "selection": selection(0, 0) })
        ),
        error_code::INVALID_PARAMS
    );
    assert!(client.shutdown());
}

#[test]
fn refactoring_sessions_go_through_their_steps() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    client.open(MAIN_RS, "fn main() { foo(1 + 2); }\n");

    let prepared = prepare(&mut client, "introduceVariable");
    let session_id = prepared["sessionId"].as_str().unwrap().to_owned();
    assert_eq!(
        prepared["data"],
        json!({
            "kind": "expressionChooser",
            "step": "targetExpression",
            "title": "Expressions",
            "candidates": [
                { "id": 0, "label": "1 + 2", "highlightRange": null },
                { "id": 1, "label": "foo(1 + 2)", "highlightRange": null }
            ]
        })
    );
    let validate = |client: &mut TestClient, input: Value| {
        client.result(
            "rover/refactoring/validate",
            json!({ "sessionId": session_id, "input": input }),
        )
    };
    assert_eq!(
        validate(
            &mut client,
            json!({ "kind": "expressionChooser", "selected": 7 })
        ),
        json!({ "valid": false, "error": "Choose one of the candidates" })
    );
    assert_eq!(
        validate(
            &mut client,
            json!({ "kind": "memberChooser", "selected": [] })
        ),
        json!({ "valid": false, "error": "Expected the input of a `expressionChooser` step, got `memberChooser`" })
    );
    assert_eq!(
        validate(
            &mut client,
            json!({ "kind": "expressionChooser", "selected": 0 })
        ),
        json!({ "valid": false, "error": "Cannot extract this expression" })
    );
    assert_eq!(
        validate(
            &mut client,
            json!({ "kind": "expressionChooser", "selected": 1 })
        ),
        json!({ "valid": true })
    );

    let apply = |client: &mut TestClient, input: Value| {
        client.send_request(
            "rover/refactoring/apply",
            json!({ "sessionId": session_id, "input": input }),
        )
    };
    let id = apply(
        &mut client,
        json!({ "kind": "expressionChooser", "selected": 1 }),
    );
    let result = client.response(&id).into_result().unwrap();
    assert_eq!(result["status"], "needsStep");
    assert_eq!(result["nextStep"]["step"], "occurrences");

    let id = apply(
        &mut client,
        json!({ "kind": "expressionChooser", "selected": 1 }),
    );
    let edit = apply_edit(&mut client, true);
    assert_eq!(
        edit["documentChanges"][0]["edits"][0]["newText"],
        "let x = 1;\n"
    );
    assert_eq!(
        client.response(&id).into_result().unwrap(),
        json!({
            "status": "applied",
            "nextStep": null,
            "conflicts": [],
            "nextSelection": {
                "uri": MAIN_RS,
                "range": { "start": { "line": 0, "character": 4 }, "end": { "line": 0, "character": 5 } }
            },
            "linkedEditRanges": [
                { "start": { "line": 0, "character": 4 }, "end": { "line": 0, "character": 5 } },
                { "start": { "line": 1, "character": 7 }, "end": { "line": 1, "character": 8 } }
            ],
            "error": null
        })
    );
    assert_eq!(
        *hooks.steps.lock(),
        [
            "IntroduceVariable/0",
            "IntroduceVariable/1",
            "IntroduceVariable/1",
            "IntroduceVariable/1",
            "IntroduceVariable/2",
        ]
    );

    let id = apply(
        &mut client,
        json!({ "kind": "expressionChooser", "selected": 1 }),
    );
    let result = client.response(&id).into_result().unwrap();
    assert_eq!(result["status"], "error");
    assert_eq!(
        result["error"],
        format!("Unknown refactoring session `{session_id}`")
    );
    assert!(client.shutdown());
}

#[test]
fn refactoring_conflicts_need_confirmation() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    client.open(MAIN_RS, "struct Foo { a: i32 }\n");
    let prepared = prepare(&mut client, "generateConstructor");
    let session_id = prepared["sessionId"].clone();
    assert_eq!(prepared["data"]["kind"], "memberChooser");
    let input = json!({ "kind": "memberChooser", "selected": [] });
    assert_eq!(
        client.result(
            "rover/refactoring/validate",
            json!({ "sessionId": session_id, "input": input })
        ),
        json!({
            "valid": true,
            "warning": "Function `foo` is private and will become inaccessible from `bar.rs`"
        })
    );
    let applied = client.result(
        "rover/refactoring/apply",
        json!({ "sessionId": session_id, "input": input }),
    );
    assert_eq!(applied["status"], "conflicts");
    assert_eq!(
        applied["conflicts"],
        json!(["Function `foo` is private and will become inaccessible from `bar.rs`"])
    );
    let id = client.send_request(
        "rover/refactoring/apply",
        json!({ "sessionId": session_id, "input": input, "forceIgnoreConflicts": true }),
    );
    apply_edit(&mut client, false);
    let rejected = client.response(&id).into_result().unwrap();
    assert_eq!(rejected["status"], "error");
    assert_eq!(
        rejected["error"],
        "The editor did not apply the refactoring"
    );
    assert!(client.shutdown());
}

#[test]
fn refactorings_without_steps_are_confirmed_and_stale_sessions_rejected() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    client.open(MAIN_RS, "impl Foo for Bar {}\n");
    let prepared = prepare(&mut client, "implementMembers");
    assert_eq!(prepared["data"]["kind"], "expressionChooser");
    assert_eq!(prepared["data"]["title"], "Implement Members");
    assert_eq!(
        prepared["data"]["candidates"][0]["highlightRange"],
        selection(16, 21)
    );
    let session_id = prepared["sessionId"].clone();
    let id = client.send_request(
        "rover/refactoring/apply",
        json!({ "sessionId": session_id, "input": { "kind": "expressionChooser", "selected": 0 } }),
    );
    apply_edit(&mut client, true);
    assert_eq!(
        client.response(&id).into_result().unwrap()["status"],
        "applied"
    );

    let prepared = prepare(&mut client, "implementMembers");
    client.notify(
        "textDocument/didChange",
        json!({
            "textDocument": { "uri": MAIN_RS, "version": 2 },
            "contentChanges": [{ "text": "impl Foo for Baz {}\n" }]
        }),
    );
    let applied = client.result(
        "rover/refactoring/apply",
        json!({ "sessionId": prepared["sessionId"], "input": { "kind": "expressionChooser", "selected": 0 } }),
    );
    assert_eq!(
        applied["error"],
        "The file changed since the refactoring started"
    );
    assert_eq!(
        prepare(&mut client, "moveFiles"),
        json!({ "error": "MoveFiles is not available here" })
    );
    assert!(client.shutdown());
}

#[test]
fn refactoring_inputs_are_checked_and_previewed() {
    let step = RefactoringPrepareData::MemberChooser(MemberChooserData {
        title: "Choose fields".into(),
        parent_name: "Foo".into(),
        parent_icon_kind: None,
        allow_empty_selection: false,
        members: vec![rover_ide::framework::refactoring::MemberChooserItem {
            id: 0,
            label: "a: i32".into(),
            icon_kind: None,
            selected_by_default: true,
        }],
    });
    assert_eq!(
        check_input(
            &step,
            &RefactoringUserInput::MemberChooser(MemberChooserInput {
                selected: Vec::new()
            })
        ),
        Err("Select at least one member".into())
    );
    assert_eq!(
        check_input(
            &target_step(),
            &RefactoringUserInput::ExpressionChooser(ExpressionChooserInput { selected: 1 })
        ),
        Ok(None)
    );
    let input = ChangeSignatureInput {
        name: "bar".into(),
        visibility: "pub(crate)".into(),
        return_type: "i32".into(),
        is_async: true,
        is_unsafe: false,
        parameters: vec![
            ChangeSignatureParameter {
                old_index: Some(0),
                pattern: "a".into(),
                ty: "u8".into(),
                default_value: String::new(),
            },
            ChangeSignatureParameter {
                old_index: None,
                pattern: "b".into(),
                ty: "&str".into(),
                default_value: "\"\"".into(),
            },
        ],
    };
    assert_eq!(
        change_signature_preview(&input),
        "pub(crate) async fn bar(a: u8, b: &str) -> i32"
    );
    let data = rover_ide::framework::refactoring::ChangeSignatureData {
        name: "foo".into(),
        visibility: String::new(),
        allows_visibility_change: true,
        visibility_hints: vec![
            "".into(),
            "pub".into(),
            "pub(crate)".into(),
            "pub(super)".into(),
        ],
        return_type: String::new(),
        is_async: false,
        is_unsafe: false,
        parameters: Vec::new(),
        signature_preview: "fn foo()".into(),
    };
    let step = RefactoringPrepareData::ChangeSignature(data);
    assert_eq!(
        check_input(&step, &RefactoringUserInput::ChangeSignature(input.clone())),
        Ok(Some(
            "pub(crate) async fn bar(a: u8, b: &str) -> i32".into()
        ))
    );
    let mut invalid = input.clone();
    invalid.name = "1bar".into();
    assert_eq!(
        check_input(&step, &RefactoringUserInput::ChangeSignature(invalid)),
        Err("Invalid function name".into())
    );
    let mut missing_default = input;
    missing_default.parameters[1].default_value.clear();
    assert_eq!(
        check_input(
            &step,
            &RefactoringUserInput::ChangeSignature(missing_default)
        ),
        Err("Default value of new parameter `b` can't be empty".into())
    );
}

#[test]
fn suggested_refactorings_are_notified_cleared_and_applied() {
    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    client.open(MAIN_RS, "fn original() {}\n");
    let change = |client: &mut TestClient, version: i32, text: &str| {
        client.notify(
            "textDocument/didChange",
            json!({
                "textDocument": { "uri": MAIN_RS, "version": version },
                "contentChanges": [{ "text": text }]
            }),
        );
    };
    change(&mut client, 2, "fn renamed() {}\n");
    let suggested = client.notification("rover/suggestedRefactoring");
    let first_id = suggested["id"].clone();
    assert_eq!(
        suggested,
        json!({
            "uri": MAIN_RS,
            "range": { "start": { "line": 0, "character": 3 }, "end": { "line": 0, "character": 10 } },
            "id": first_id,
            "kind": "rename",
            "label": "Rename usages of 'original' to 'renamed'",
            "oldSignature": "fn original()",
            "newSignature": "fn renamed()",
            "newParameters": [{ "name": "x", "ty": "i32" }]
        })
    );
    change(&mut client, 3, "fn other() {}\n");
    assert_eq!(
        client.notification("rover/suggestedRefactoring"),
        json!({ "uri": MAIN_RS, "cleared": true })
    );
    change(&mut client, 4, "fn renamed() {}\n");
    let second_id = client.notification("rover/suggestedRefactoring")["id"].clone();
    assert_ne!(first_id, second_id);

    let applied = client.result(
        "rover/suggestedRefactoring/apply",
        json!({ "id": first_id, "newParameterValues": [] }),
    );
    assert_eq!(applied["applied"], false);
    let id = client.send_request(
        "rover/suggestedRefactoring/apply",
        json!({ "id": second_id, "newParameterValues": [{ "paramName": "x", "expression": "42" }] }),
    );
    let edit = apply_edit(&mut client, true);
    assert_eq!(
        edit["documentChanges"][0]["edits"][0]["newText"],
        "// renamed(42)\n"
    );
    assert_eq!(
        client.response(&id).into_result().unwrap(),
        json!({ "applied": true })
    );
    assert!(client.shutdown());
}

// Console

#[test]
fn console_communication_strips_markers_and_prompts() {
    let mut communication = Communication::default();
    assert_eq!(communication.process_text(">> "), (String::new(), None));
    assert!(communication.on_execution_begin("  let x = 1; "));
    assert!(!communication.on_execution_begin("x"));
    assert_eq!(
        communication.process_text("output\r\n"),
        ("output\n".to_owned(), None)
    );
    assert_eq!(
        communication.process_text("done\u{0091}"),
        (
            "done".to_owned(),
            Some(FinishedExecution {
                success: true,
                command: Some("let x = 1;".into()),
            })
        )
    );
    assert!(!communication.is_executing());
    assert!(communication.on_execution_begin("panic!()"));
    assert_eq!(
        communication.process_text("\u{0092}"),
        (
            String::new(),
            Some(FinishedExecution {
                success: false,
                command: Some("panic!()".into()),
            })
        )
    );
}

/// A directory removed when dropped.
struct TempDir(std::path::PathBuf);

impl TempDir {
    fn new(name: &str) -> TempDir {
        let path = std::env::temp_dir().join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        TempDir(path)
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn console_output(client: &mut TestClient) -> ConsoleOutputParams {
    serde_json::from_value(client.notification("rover/consoleOutput")).unwrap()
}

/// The output of the console up to the end of the current execution.
fn execution_output(client: &mut TestClient) -> (String, Option<ExecutionFinished>) {
    let mut text = String::new();
    loop {
        let output = console_output(client);
        text.push_str(&output.text);
        if output.execution_finished.is_some() {
            return (text, output.execution_finished);
        }
    }
}

#[cfg(unix)]
#[test]
fn console_runs_evcxr_and_reports_its_output() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new("rover-lsp-console");
    let evcxr = directory.0.join("evcxr");
    std::fs::write(
        &evcxr,
        "#!/bin/sh\n\
         while IFS= read -r line; do\n\
           case \"$line\" in\n\
             fail*) printf 'error: %s\\n' \"$line\"; printf '\\302\\222' ;;\n\
             *) printf 'ok: %s\\n' \"$line\"; printf '\\302\\221' ;;\n\
           esac\n\
         done\n",
    )
    .unwrap();
    std::fs::set_permissions(&evcxr, std::fs::Permissions::from_mode(0o755)).unwrap();

    let hooks = Arc::new(ProtocolHooks::default());
    let mut client = client(&hooks);
    let missing = client.result("rover/console/start", json!({}));
    assert_eq!(missing["evcxrInstalled"], false);
    assert_eq!(missing["error"], "Evcxr executable not found");
    *hooks.evcxr.lock() = Some(ConsoleLaunch {
        program: evcxr.to_str().unwrap().into(),
        working_directory: directory.0.to_str().unwrap().into(),
    });
    let started = client.result("rover/console/start", json!({ "manifestPath": MANIFEST }));
    assert_eq!(started["evcxrInstalled"], true);
    assert!(started.get("error").is_none(), "{started}");
    let session_id = started["sessionId"].as_str().unwrap().to_owned();

    let eval = |client: &mut TestClient, code: &str| {
        client.result(
            "rover/console/eval",
            json!({ "sessionId": session_id, "code": code }),
        )
    };
    assert_eq!(
        eval(&mut client, "let x =\n1;"),
        json!({ "accepted": true })
    );
    let (text, finished) = execution_output(&mut client);
    assert_eq!(text, "ok: let x =\u{2028}1;\n");
    assert_eq!(finished, Some(ExecutionFinished { success: true }));
    assert_eq!(eval(&mut client, "fail now"), json!({ "accepted": true }));
    let (text, finished) = execution_output(&mut client);
    assert_eq!(text, "error: fail now\n");
    assert_eq!(finished, Some(ExecutionFinished { success: false }));

    assert_eq!(
        client.result(
            "rover/console/variables",
            json!({ "sessionId": session_id })
        ),
        json!({ "items": [{ "name": "x", "kind": "variable", "detail": "x: i32", "typeText": "i32", "children": [] }] })
    );
    let completions = client.result(
        "rover/console/complete",
        json!({ "sessionId": session_id, "code": "let y = x.\n", "position": { "line": 0, "character": 10 } }),
    );
    assert_eq!(completions["items"][0]["label"], "x");
    assert_eq!(
        *hooks.completed.lock(),
        [(
            session_id.clone(),
            "let y = x.\n".to_owned(),
            TextSize::new(10)
        )]
    );
    assert_eq!(
        *hooks.executed.lock(),
        [
            (session_id.clone(), Some("let x =\n1;".to_owned()), true),
            (session_id.clone(), Some("fail now".to_owned()), false),
        ]
    );

    let restarted = client.result("rover/console/restart", json!({ "sessionId": session_id }));
    let new_session = restarted["sessionId"].as_str().unwrap().to_owned();
    assert_ne!(new_session, session_id);
    assert_eq!(eval(&mut client, "1"), json!({ "accepted": false }));
    assert_eq!(
        client.result("rover/console/stop", json!({ "sessionId": new_session })),
        json!({ "stopped": true })
    );
    assert_eq!(
        client.result("rover/console/stop", json!({ "sessionId": new_session })),
        json!({ "stopped": false })
    );
    loop {
        let output = console_output(&mut client);
        if output.stream == ConsoleStream::System && output.session_id == new_session {
            assert!(output.text.contains("Process finished"));
            break;
        }
    }
    assert!(client.shutdown());
}

// Wire format

#[test]
fn notifications_match_the_wire_format() {
    assert_eq!(
        serde_json::to_value(LinterStatusParams {
            status: crate::protocol::LinterStatus {
                tool: LinterTool::Clippy,
                run_on_the_fly: true,
                in_progress: false,
                last_duration_ms: Some(1200),
            },
            slow_run_warning: true,
        })
        .unwrap(),
        json!({ "tool": "clippy", "runOnTheFly": true, "inProgress": false, "lastDurationMs": 1200, "slowRunWarning": true })
    );
    assert_eq!(
        serde_json::to_value(Banner {
            kind: BannerKind::FileNotInCargoProject,
            uri: Some(lsp::Url::parse(MAIN_RS).unwrap()),
            message: BannerKind::FileNotInCargoProject.message().into(),
        })
        .unwrap(),
        json!({
            "kind": "fileNotInCargoProject",
            "uri": MAIN_RS,
            "message": "This file does not belong to any Cargo project."
        })
    );
    assert_eq!(
        serde_json::to_value(ConsoleOutputParams {
            session_id: "3".into(),
            stream: ConsoleStream::Stderr,
            text: "boom".into(),
            execution_finished: Some(ExecutionFinished { success: false }),
        })
        .unwrap(),
        json!({ "sessionId": "3", "stream": "stderr", "text": "boom", "executionFinished": { "success": false } })
    );
    let cleared: SuggestedRefactoringParams =
        serde_json::from_value(json!({ "uri": MAIN_RS, "cleared": true })).unwrap();
    assert_eq!(
        cleared,
        SuggestedRefactoringParams::Cleared {
            uri: lsp::Url::parse(MAIN_RS).unwrap(),
            cleared: true,
        }
    );
    let created = FileSystemEdit::Create {
        path: VfsPath::new_local("/a.rs"),
        text: String::new(),
    };
    assert!(matches!(created, FileSystemEdit::Create { .. }));
}

#[test]
fn flycheck_messages_become_rustc_diagnostics() {
    use rover_db::Change;

    let db = RoverDb::new();
    let path = VfsPath::new_local("/rover-lsp-flycheck/src/lib.rs");
    let mut change = Change::new();
    change.set_file_text(path, "fn é() {\n    let unused = 1;\n}\n");
    db.apply_change(change).unwrap();
    let span = |start: u32, end: u32| {
        json!({
            "file_name": "src/lib.rs",
            "byte_start": start,
            "byte_end": end,
            "line_start": 2,
            "line_end": 2,
            "column_start": 9,
            "column_end": 15,
            "is_primary": true,
            "text": [],
            "label": null,
            "suggested_replacement": null,
            "suggestion_applicability": null,
            "expansion": null
        })
    };
    let message = |level: &str, text: &str, code: Option<&str>, spans: Value| {
        json!({
            "reason": "compiler-message",
            "package_id": "flycheck 0.1.0",
            "target": { "kind": ["lib"], "crate_types": ["lib"], "name": "flycheck", "src_path": "/rover-lsp-flycheck/src/lib.rs" },
            "message": {
                "children": [{ "children": [], "code": null, "level": "help", "message": "prefix it with an underscore: `_unused`", "rendered": null, "spans": [] }],
                "code": code.map(|code| json!({ "code": code, "explanation": null })),
                "level": level,
                "message": text,
                "rendered": null,
                "spans": spans
            }
        })
        .to_string()
    };
    let lines = vec![
        message(
            "warning",
            "unused variable: `unused`",
            Some("unused_variables"),
            json!([span(18, 24)]),
        ),
        message("error", "aborting due to 1 previous error", None, json!([])),
        message(
            "error",
            "mismatched types",
            Some("E0308"),
            json!([span(18, 24)]),
        ),
        "   Compiling flycheck v0.1.0".to_owned(),
    ];
    let result = rover_ide::annotator::RsExternalLinterResult::new(&lines, 10);
    let mut diagnostics = FxHashMap::default();
    crate::engine::flycheck::diagnostics(
        &db,
        camino::Utf8Path::new("/rover-lsp-flycheck"),
        &result,
        &mut diagnostics,
    );
    let uri = lsp::Url::parse("file:///rover-lsp-flycheck/src/lib.rs").unwrap();
    assert_eq!(
        serde_json::to_value(&diagnostics[&uri]).unwrap(),
        json!([
            {
                "range": { "start": { "line": 1, "character": 8 }, "end": { "line": 1, "character": 14 } },
                "severity": 2,
                "code": "unused_variables",
                "source": "rustc",
                "message": "unused variable: `unused`\nhelp: prefix it with an underscore: `_unused`"
            },
            {
                "range": { "start": { "line": 1, "character": 8 }, "end": { "line": 1, "character": 14 } },
                "severity": 1,
                "code": "E0308",
                "codeDescription": { "href": "https://doc.rust-lang.org/error_codes/E0308.html" },
                "source": "rustc",
                "message": "mismatched types\nhelp: prefix it with an underscore: `_unused`"
            }
        ])
    );
    assert_eq!(diagnostics.len(), 1);
}

#[test]
fn flycheck_suggestions_become_atomic_code_actions() {
    use rover_db::Change;

    const TEXT: &str = "#[derive(Debug)]\nstruct Pt { x: i32 }\nfn foo(x: &str) -> &str { x }\n";
    let db = RoverDb::new();
    let path = VfsPath::new_local("/rover-lsp-flycheck-fixes/src/lib.rs");
    let mut change = Change::new();
    change.set_file_text(path.clone(), TEXT);
    db.apply_change(change).unwrap();
    let file_id = db.vfs().file_id(&path).unwrap();
    let offset = |needle: &str| TEXT.find(needle).unwrap() as u32;
    let span = |start: u32, end: u32, replacement: Option<&str>, applicability: Option<&str>| {
        json!({
            "file_name": "src/lib.rs",
            "byte_start": start,
            "byte_end": end,
            "line_start": 1,
            "line_end": 1,
            "column_start": 1,
            "column_end": 1,
            "is_primary": true,
            "text": [],
            "label": null,
            "suggested_replacement": replacement,
            "suggestion_applicability": applicability,
            "expansion": null
        })
    };
    let message = |text: &str, code: &str, spans: Value, children: Value| {
        json!({
            "reason": "compiler-message",
            "package_id": "fixes 0.1.0",
            "target": { "kind": ["lib"], "crate_types": ["lib"], "name": "fixes", "src_path": "/rover-lsp-flycheck-fixes/src/lib.rs" },
            "message": {
                "children": children,
                "code": { "code": code, "explanation": null },
                "level": "error",
                "message": text,
                "rendered": null,
                "spans": spans
            }
        })
        .to_string()
    };
    let help = |text: &str, spans: Value| json!({ "children": [], "code": null, "level": "help", "message": text, "rendered": null, "spans": spans });
    let struct_ = offset("struct");
    let lifetime = offset("(x");
    let param = offset("&str");
    let ret = TEXT.rfind("&str").unwrap() as u32;
    let lines = vec![
        message(
            "the trait bound `Pt: Clone` is not satisfied",
            "E0277",
            json!([span(struct_, struct_ + 6, None, None)]),
            json!([help(
                "consider annotating `Pt` with `#[derive(Clone)]`",
                json!([span(
                    struct_,
                    struct_,
                    Some("#[derive(Clone)]\n"),
                    Some("MaybeIncorrect")
                )]),
            )]),
        ),
        message(
            "missing lifetime specifier",
            "E0106",
            json!([span(ret, ret + 1, None, None)]),
            json!([help(
                "consider introducing a named lifetime parameter",
                json!([
                    span(lifetime, lifetime, Some("<'a>"), Some("MachineApplicable")),
                    span(param, param + 4, Some("&'a str"), Some("MachineApplicable")),
                    span(ret, ret + 4, Some("&'a str"), Some("MachineApplicable")),
                ]),
            )]),
        ),
    ];
    let result = rover_ide::annotator::RsExternalLinterResult::new(&lines, 10);
    let mut diagnostics = FxHashMap::default();
    crate::engine::flycheck::diagnostics(
        &db,
        camino::Utf8Path::new("/rover-lsp-flycheck-fixes"),
        &result,
        &mut diagnostics,
    );
    let uri = lsp::Url::parse("file:///rover-lsp-flycheck-fixes/src/lib.rs").unwrap();
    let diagnostics = diagnostics.remove(&uri).unwrap();
    assert_eq!(diagnostics.len(), 2);

    let actions = |db: &RoverDb, diagnostic: &lsp::Diagnostic| -> Value {
        let file_id = db.vfs().file_id(&path).unwrap();
        let context = lsp::CodeActionContext {
            diagnostics: vec![diagnostic.clone()],
            only: None,
            trigger_kind: None,
        };
        let range = FileRange {
            file_id,
            range: TextRange::empty(TextSize::new(0)),
        };
        let actions = crate::engine::flycheck::code_actions(db, range, &context);
        let actions: Vec<Value> = actions
            .iter()
            .map(|it| {
                let lsp::CodeActionOrCommand::CodeAction(action) = it else {
                    panic!("a command: {it:?}");
                };
                json!({
                    "title": action.title,
                    "isPreferred": action.is_preferred,
                    "edits": action.edit.as_ref().unwrap().changes.as_ref().unwrap()[&uri],
                })
            })
            .collect();
        json!(actions)
    };
    let edit = |line: u32, start: u32, end: u32, text: &str| {
        json!({
            "range": { "start": { "line": line, "character": start }, "end": { "line": line, "character": end } },
            "newText": text,
        })
    };

    // `#[derive(Clone)]` joins the existing `derive` attribute
    assert_eq!(
        actions(&db, &diagnostics[0]),
        json!([{
            "title": "External Linter: consider annotating `Pt` with `#[derive(Clone)]`",
            "isPreferred": null,
            "edits": [edit(0, 14, 14, ", Clone")],
        }])
    );
    // Every span of the multipart suggestion is replaced by the one action
    let lifetime_edits = json!([{
        "title": "External Linter: consider introducing a named lifetime parameter",
        "isPreferred": true,
        "edits": [edit(2, 6, 6, "<'a>"), edit(2, 10, 14, "&'a str"), edit(2, 19, 23, "&'a str")],
    }]);
    assert_eq!(actions(&db, &diagnostics[1]), lifetime_edits);

    // A line inserted above moves the diagnostic and the edits with it
    let mut change = Change::new();
    change.set_file_text(path.clone(), format!("\n{TEXT}"));
    db.apply_change(change).unwrap();
    let mut moved = diagnostics[1].clone();
    moved.range.start.line += 1;
    moved.range.end.line += 1;
    assert_eq!(
        actions(&db, &moved),
        json!([{
            "title": "External Linter: consider introducing a named lifetime parameter",
            "isPreferred": true,
            "edits": [edit(3, 6, 6, "<'a>"), edit(3, 10, 14, "&'a str"), edit(3, 19, 23, "&'a str")],
        }])
    );

    // Outdated fixes are not offered
    let mut change = Change::new();
    change.set_file_text(path.clone(), TEXT.replace("x: &str", "y: String"));
    db.apply_change(change).unwrap();
    assert_eq!(actions(&db, &diagnostics[1]), json!([]));
    assert_eq!(db.vfs().file_id(&path), Some(file_id));
}

#[test]
fn flycheck_unused_imports_keep_their_fixes_and_imports() {
    use rover_db::Change;

    use crate::protocol::{UnusedImportSpan, UnusedImportsData};

    const TEXT: &str = "use std::io::{Read, Write};\n";
    let db = RoverDb::new();
    let path = VfsPath::new_local("/rover-lsp-flycheck-unused/src/lib.rs");
    let mut change = Change::new();
    change.set_file_text(path.clone(), TEXT);
    db.apply_change(change).unwrap();
    let file_id = db.vfs().file_id(&path).unwrap();
    let span = |start: u32, end: u32, replacement: Option<&str>| {
        json!({
            "file_name": "src/lib.rs",
            "byte_start": start,
            "byte_end": end,
            "line_start": 1,
            "line_end": 1,
            "column_start": start + 1,
            "column_end": end + 1,
            "is_primary": true,
            "text": [],
            "label": null,
            "suggested_replacement": replacement,
            "suggestion_applicability": replacement.map(|_| "MachineApplicable"),
            "expansion": null
        })
    };
    let line = json!({
        "reason": "compiler-message",
        "package_id": "unused 0.1.0",
        "target": { "kind": ["lib"], "crate_types": ["lib"], "name": "unused", "src_path": "/rover-lsp-flycheck-unused/src/lib.rs" },
        "message": {
            "children": [{
                "children": [],
                "code": null,
                "level": "help",
                "message": "remove the whole `use` item",
                "rendered": null,
                "spans": [span(0, 28, Some(""))]
            }],
            "code": { "code": "unused_imports", "explanation": null },
            "level": "warning",
            "message": "unused imports: `Read` and `Write`",
            "rendered": null,
            "spans": [span(14, 18, None), span(20, 25, None)]
        }
    })
    .to_string();
    let result = rover_ide::annotator::RsExternalLinterResult::new(&[line], 10);
    let mut diagnostics = FxHashMap::default();
    crate::engine::flycheck::diagnostics(
        &db,
        camino::Utf8Path::new("/rover-lsp-flycheck-unused"),
        &result,
        &mut diagnostics,
    );
    let uri = lsp::Url::parse("file:///rover-lsp-flycheck-unused/src/lib.rs").unwrap();
    let diagnostics = &diagnostics[&uri];
    assert_eq!(diagnostics.len(), 1);
    assert_eq!(
        UnusedImportsData::from_diagnostic(&diagnostics[0])
            .unwrap()
            .unused_imports,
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
    let context = lsp::CodeActionContext {
        diagnostics: diagnostics.clone(),
        only: None,
        trigger_kind: None,
    };
    let range = FileRange {
        file_id,
        range: TextRange::empty(TextSize::new(0)),
    };
    let actions = crate::engine::flycheck::code_actions(&db, range, &context);
    let titles: Vec<&str> = actions
        .iter()
        .map(|action| match action {
            lsp::CodeActionOrCommand::CodeAction(action) => action.title.as_str(),
            lsp::CodeActionOrCommand::Command(command) => command.title.as_str(),
        })
        .collect();
    assert_eq!(titles, ["External Linter: remove the whole `use` item"]);
}

/// A Cargo project in a temporary directory loaded by the real engine, with `toolchain_path` as
/// the toolchain if given.
#[cfg(unix)]
struct LoadedProject {
    client: TestClient,
    root: std::path::PathBuf,
    version: i32,
}

#[cfg(unix)]
impl LoadedProject {
    fn start(root: &std::path::Path, toolchain_path: Option<&std::path::Path>) -> LoadedProject {
        let root = root.canonicalize().unwrap();
        let mut client = TestClient::start_with_timeout(
            Arc::new(crate::engine::RoverEngine::new()),
            Duration::from_secs(900),
        );
        let options = match toolchain_path {
            Some(path) => json!({ "toolchainPath": path }),
            None => json!({}),
        };
        client.result(
            "initialize",
            json!({
                "processId": null,
                "rootUri": lsp::Url::from_directory_path(&root).unwrap(),
                "initializationOptions": options,
                "capabilities": {
                    "textDocument": { "definition": { "linkSupport": true } },
                    "experimental": { "serverStatusNotification": true }
                }
            }),
        );
        client.notify("initialized", json!({}));
        LoadedProject {
            client,
            root,
            version: 0,
        }
    }

    /// The status reporting that the projects are loaded.
    fn loaded_status(&mut self) -> Value {
        loop {
            let status = self.client.notification("experimental/serverStatus");
            if status["quiescent"] == true {
                return status;
            }
        }
    }

    fn open(&mut self, relative: &str) -> (String, String) {
        let path = self.root.join(relative);
        let text = std::fs::read_to_string(&path).unwrap();
        let uri = lsp::Url::from_file_path(&path).unwrap().to_string();
        self.version += 1;
        self.client.notify(
            "textDocument/didOpen",
            json!({
                "textDocument": {
                    "uri": uri, "languageId": "rust", "version": self.version, "text": text
                }
            }),
        );
        (uri, text)
    }

    /// The URI of the definition of `needle` in `text`.
    fn definition(&mut self, uri: &str, text: &str, needle: &str) -> String {
        let params = super::engine::at(uri, text, needle, 0);
        let definition = loop {
            let response = self
                .client
                .request("textDocument/definition", params.clone());
            match response.error {
                Some(error) if error.code == error_code::CONTENT_MODIFIED => continue,
                Some(error) => panic!("`textDocument/definition` failed: {error:?}"),
                None => break response.result.unwrap_or(Value::Null),
            }
        };
        let target = &definition[0];
        target["targetUri"]
            .as_str()
            .or_else(|| target["uri"].as_str())
            .unwrap_or_else(|| panic!("no definition of `{needle}`: {definition}"))
            .to_owned()
    }

    /// The banners of the next `rover/bannerState` with any.
    fn banners(&mut self) -> Vec<Banner> {
        loop {
            let params = self.client.notification("rover/bannerState");
            let banners: Vec<Banner> = serde_json::from_value(params["banners"].clone()).unwrap();
            if !banners.is_empty() {
                return banners;
            }
        }
    }

    fn shutdown(mut self) {
        let _ = self.client.request("shutdown", Value::Null);
        self.client.notify("exit", Value::Null);
    }
}

#[cfg(unix)]
fn write_files(root: &std::path::Path, files: &[(&str, &str)]) {
    for (relative, text) in files {
        let path = root.join(relative);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
}

/// The sysroot of the toolchain running the tests, if it has the standard library sources.
#[cfg(unix)]
fn sysroot_with_sources() -> Option<std::path::PathBuf> {
    let output = std::process::Command::new("rustc")
        .args(["--print", "sysroot"])
        .current_dir(std::env::temp_dir())
        .output()
        .ok()?;
    let sysroot = std::path::PathBuf::from(String::from_utf8(output.stdout).ok()?.trim());
    sysroot
        .join("lib/rustlib/src/rust/library/core")
        .is_dir()
        .then_some(sysroot)
}

#[cfg(unix)]
#[test]
fn failing_cargo_metadata_is_reported_and_the_workspace_members_are_analyzed() {
    use std::os::unix::fs::PermissionsExt;

    let Some(sysroot) = sysroot_with_sources() else {
        eprintln!("SKIP: no toolchain with the standard library sources");
        return;
    };
    let directory = TempDir::new("rover-lsp-metadata-failure");
    // A `cargo` failing to resolve the dependencies, like Cargo with a renamed path dependency.
    let bin = directory.0.join("bin");
    let real = |tool: &str| sysroot.join("bin").join(tool);
    let tools = [
        (
            "cargo",
            format!(
                "#!/bin/sh\n\
                 if [ \"$1\" = metadata ]; then\n\
                   case \" $* \" in\n\
                     *\" --no-deps \"*) ;;\n\
                     *) echo 'error: no matching package named `util-old` found' >&2; exit 101 ;;\n\
                   esac\n\
                 fi\n\
                 RUSTC='{}' exec '{}' \"$@\"\n",
                real("rustc").display(),
                real("cargo").display()
            ),
        ),
        (
            "rustc",
            format!("#!/bin/sh\nexec '{}' \"$@\"\n", real("rustc").display()),
        ),
    ];
    std::fs::create_dir_all(&bin).unwrap();
    for (name, script) in &tools {
        let path = bin.join(name);
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    let project = directory.0.join("project");
    write_files(
        &project,
        &[
            (
                "Cargo.toml",
                "[workspace]\nmembers = [\"util\"]\n\n[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[dependencies]\nutil = { path = \"util\" }\n",
            ),
            (
                "src/lib.rs",
                "pub fn app() -> Option<u32> {\n    Some(util::util())\n}\n",
            ),
            (
                "util/Cargo.toml",
                "[package]\nname = \"util\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            ("util/src/lib.rs", "pub fn util() -> u32 {\n    1\n}\n"),
        ],
    );

    let mut session = LoadedProject::start(&project, Some(&bin));
    let status = session.loaded_status();
    let message = status["message"].as_str().unwrap().to_owned();
    assert_eq!(status["health"], "warning", "{status}");
    assert!(
        message.contains(
            "app failed: Failed to run Cargo: no matching package named `util-old` found \
             (analyzing the workspace members without their dependencies)"
        ),
        "{message}"
    );

    let (uri, text) = session.open("src/lib.rs");
    assert!(
        session
            .definition(&uri, &text, "Some")
            .contains("core/src/option.rs")
    );
    assert!(
        session
            .definition(&uri, &text, "util()")
            .ends_with("util/src/lib.rs")
    );
    let banners = session.banners();
    assert_eq!(banners.len(), 1, "{banners:?}");
    assert_eq!(banners[0].kind, BannerKind::NoCargoProjects);
    assert_eq!(banners[0].uri.as_ref().map(ToString::to_string), Some(uri));
    assert!(
        banners[0].message.starts_with(
            "Cargo project `app` failed to load: Failed to run Cargo: no matching package"
        ),
        "{}",
        banners[0].message
    );
    session.shutdown();
}

/// Rustup proxies with a `rust-toolchain.toml` pinning a toolchain that isn't installed.
#[cfg(unix)]
#[test]
fn missing_pinned_toolchain_is_reported_and_the_default_toolchain_is_used() {
    let has_rustup = rover_cargo::toolchain::suggest()
        .is_some_and(|toolchain| toolchain.has_executable("rustup"));
    let source = std::env::var("RUSTUP_TOOLCHAIN_SOURCE").ok();
    let explicit = std::env::var("RUSTUP_TOOLCHAIN").is_ok_and(|it| !it.is_empty())
        && source.is_none_or(|it| it == "env");
    if !has_rustup || explicit || sysroot_with_sources().is_none() {
        eprintln!("SKIP: needs rustup and no RUSTUP_TOOLCHAIN set by the user");
        return;
    }
    let directory = TempDir::new("rover-lsp-missing-toolchain");
    write_files(
        &directory.0,
        &[
            (
                "rust-toolchain.toml",
                "[toolchain]\nchannel = \"rover-lsp-missing-toolchain\"\n",
            ),
            (
                "Cargo.toml",
                "[package]\nname = \"pinned\"\nversion = \"0.1.0\"\nedition = \"2021\"\n",
            ),
            (
                "src/lib.rs",
                "pub fn pinned() -> Option<u32> {\n    Some(1)\n}\n",
            ),
        ],
    );

    let mut session = LoadedProject::start(&directory.0, None);
    let status = session.loaded_status();
    let message = status["message"].as_str().unwrap().to_owned();
    assert_eq!(status["health"], "warning", "{status}");
    assert!(
        message.contains("pinned (1 member): Toolchain `rover-lsp-missing-toolchain` pinned by `")
            && message.contains("is not installed, using the default toolchain `"),
        "{message}"
    );

    let (uri, text) = session.open("src/lib.rs");
    assert!(
        session
            .definition(&uri, &text, "Some")
            .contains("core/src/option.rs")
    );
    let banners = session.banners();
    assert_eq!(banners.len(), 1, "{banners:?}");
    assert_eq!(banners[0].kind, BannerKind::NoRustToolchain);
    assert!(
        banners[0]
            .message
            .starts_with("Toolchain `rover-lsp-missing-toolchain` pinned by"),
        "{}",
        banners[0].message
    );
    session.shutdown();
}
