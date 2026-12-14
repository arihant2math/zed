use std::{
    ffi::OsString,
    future::Future,
    iter,
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Result, anyhow};
use async_trait::async_trait;
use collections::{HashMap, HashSet};
use futures::lock::OwnedMutexGuard;
use gpui::{App, AppContext as _, AsyncApp};
use language::{
    ClientCommand, CodeLabel, CodeLabelExt as _, DynLspInstaller as _, Language, LanguageName,
    LanguageServerName, LspAdapter, LspAdapterDelegate, LspInstaller, Symbol, Toolchain,
};
use lsp::{InitializeParams, LanguageServerBinary, LanguageServerBinaryOptions, LanguageServerId};
use project::project_settings::ProjectSettings;
use serde_json::{Value, json};
use settings::Settings as _;
use util::command::{Stdio, new_command};
use util::merge_json_value_into;
use util::paths::PathStyle;

use crate::rust::RustLspAdapter;

pub const ROVER_SERVER_NAME: LanguageServerName = LanguageServerName::new_static("rover");

const BINARY_PATH_ENV_VAR: &str = "ROVER_LSP_PATH";
const BINARY_NAME: &str = "rover-lsp";
const BINARY_FILE_NAME: &str = if cfg!(windows) {
    "rover-lsp.exe"
} else {
    "rover-lsp"
};
const BINARY_NOT_FOUND: &str =
    "rover-lsp binary not found; set ROVER_LSP_PATH or lsp.rover.binary.path, or build rover-lsp";

pub struct RoverLspAdapter;

impl RoverLspAdapter {
    fn server_binary(path: PathBuf, env: HashMap<String, String>) -> LanguageServerBinary {
        LanguageServerBinary {
            path,
            arguments: vec!["--stdio".into()],
            env: Some(env),
        }
    }
}

/// Paths where `rover-lsp` may live, in order of preference, excluding the `PATH` lookup.
fn binary_candidates(
    shell_env: &HashMap<String, String>,
    process_env: Option<OsString>,
    current_exe: Option<&Path>,
    worktree_root: &Path,
    include_source_builds: bool,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    candidates.extend(
        shell_env
            .get(BINARY_PATH_ENV_VAR)
            .filter(|path| !path.is_empty())
            .map(PathBuf::from),
    );
    candidates.extend(
        process_env
            .filter(|path| !path.is_empty())
            .map(PathBuf::from),
    );
    let exe_dir = current_exe.and_then(Path::parent);
    candidates.extend(exe_dir.map(|dir| dir.join(BINARY_FILE_NAME)));
    if include_source_builds {
        let roots = iter::once(worktree_root).chain(exe_dir.into_iter().flat_map(Path::ancestors));
        for root in roots {
            for profile in ["release", "debug"] {
                candidates.push(
                    root.join("rover")
                        .join("target")
                        .join(profile)
                        .join(BINARY_FILE_NAME),
                );
            }
        }
    }

    let mut seen = HashSet::default();
    candidates.retain(|candidate| seen.insert(candidate.clone()));
    candidates
}

/// Returns the first candidate that runs, falling back to the `PATH` lookup.
async fn find_binary<F: Future<Output = bool>>(
    candidates: Vec<PathBuf>,
    path_lookup: impl Future<Output = Option<PathBuf>>,
    runs: impl Fn(PathBuf) -> F,
) -> Option<PathBuf> {
    for candidate in candidates {
        if runs(candidate.clone()).await {
            return Some(candidate);
        }
    }
    let path = path_lookup.await?;
    runs(path.clone()).await.then_some(path)
}

fn url_argument(arguments: &[Value]) -> Option<String> {
    match arguments.first()? {
        Value::String(url) => Some(url.clone()),
        Value::Object(object) => object.get("url")?.as_str().map(str::to_owned),
        _ => None,
    }
}

/// Reshapes a `rover-lsp` completion item into what [`RustLspAdapter`] expects from
/// rust-analyzer, returning the text to show after its label.
///
/// `rover-lsp` follows the LSP meaning of `labelDetails`: `detail` is shown right after the label
/// (`(&self)`, `(self) of Into<_>`, ` { ... } (std::collections::HashMap)`) and `description` is
/// the type. rust-analyzer puts the whole function signature (`fn(&self) -> f64`) in
/// `description` and import hints in `detail`, which the Rust adapter wraps in parentheses.
fn rust_analyzer_shaped(completion: &lsp::CompletionItem) -> (lsp::CompletionItem, Option<String>) {
    let mut completion = completion.clone();
    let Some(label_details) = completion.label_details.as_mut() else {
        return (completion, None);
    };
    let Some(tail) = label_details.detail.take().filter(|tail| !tail.is_empty()) else {
        return (completion, None);
    };
    let is_function = matches!(
        completion.kind,
        Some(lsp::CompletionItemKind::FUNCTION | lsp::CompletionItemKind::METHOD)
    );
    let Some(parameters_end) = is_function.then(|| closing_parenthesis(&tail)).flatten() else {
        return (completion, Some(tail));
    };
    let (parameters, rest) = tail.split_at(parameters_end + 1);
    let mut signature = format!("fn{parameters}");
    if let Some(return_type) = label_details
        .description
        .as_deref()
        .or(completion.detail.as_deref())
        .map(str::trim)
        .filter(|return_type| !return_type.is_empty() && *return_type != "()")
    {
        signature.push_str(" -> ");
        signature.push_str(return_type);
    }
    label_details.description = Some(signature.clone());
    completion.detail = Some(signature);
    (completion, (!rest.is_empty()).then(|| rest.to_owned()))
}

/// The byte index of the parenthesis closing the one `text` starts with.
fn closing_parenthesis(text: &str) -> Option<usize> {
    if !text.starts_with('(') {
        return None;
    }
    let mut depth = 0usize;
    for (index, char) in text.char_indices() {
        match char {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

impl LspInstaller for RoverLspAdapter {
    type BinaryVersion = ();

    async fn check_if_user_installed(
        &self,
        delegate: &Arc<dyn LspAdapterDelegate>,
        _: Option<Toolchain>,
        cx: &AsyncApp,
    ) -> Option<LanguageServerBinary> {
        let delegate = delegate.clone();
        cx.background_spawn(async move {
            let env = delegate.shell_env().await;
            let current_exe = std::env::current_exe().ok();
            let candidates = binary_candidates(
                &env,
                std::env::var_os(BINARY_PATH_ENV_VAR),
                current_exe.as_deref(),
                delegate.worktree_root_path(),
                cfg!(debug_assertions),
            );
            let runs = |path: PathBuf| {
                let delegate = delegate.clone();
                let env = env.clone();
                async move {
                    let binary = LanguageServerBinary {
                        path: path.clone(),
                        arguments: vec!["--version".into()],
                        env: Some(env),
                    };
                    match delegate.try_exec(binary).await {
                        Ok(()) => true,
                        Err(error) => {
                            log::debug!("failed to run rover-lsp candidate {path:?}: {error:#}");
                            false
                        }
                    }
                }
            };
            let path = find_binary(candidates, delegate.which(BINARY_NAME.as_ref()), runs).await?;
            Some(Self::server_binary(path, env))
        })
        .await
    }

    async fn fetch_latest_server_version(
        &self,
        _: &Arc<dyn LspAdapterDelegate>,
        _: bool,
        _: &mut AsyncApp,
    ) -> Result<()> {
        Err(anyhow!(BINARY_NOT_FOUND))
    }

    fn fetch_server_binary(
        &self,
        _: (),
        _: PathBuf,
        _: &Arc<dyn LspAdapterDelegate>,
        _: AsyncApp,
    ) -> impl Future<Output = Result<LanguageServerBinary>> + use<> {
        async { Err(anyhow!(BINARY_NOT_FOUND)) }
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

#[async_trait(?Send)]
impl LspAdapter for RoverLspAdapter {
    fn name(&self) -> LanguageServerName {
        ROVER_SERVER_NAME
    }

    fn disk_based_diagnostic_sources(&self) -> Vec<String> {
        vec!["rustc".to_owned()]
    }

    fn disk_based_diagnostics_progress_token(&self) -> Option<String> {
        Some("rust-analyzer/flycheck".into())
    }

    fn process_diagnostics(
        &self,
        params: &mut lsp::PublishDiagnosticsParams,
        server_id: LanguageServerId,
    ) {
        RustLspAdapter.process_diagnostics(params, server_id);
    }

    fn diagnostic_message_to_markdown(&self, message: &str) -> Option<String> {
        RustLspAdapter.diagnostic_message_to_markdown(message)
    }

    async fn label_for_completion(
        &self,
        completion: &lsp::CompletionItem,
        language: &Arc<Language>,
    ) -> Option<CodeLabel> {
        if language.name().as_ref() != "Rust" {
            return None;
        }
        let (completion, tail) = rust_analyzer_shaped(completion);
        let mut label = match RustLspAdapter
            .label_for_completion(&completion, language)
            .await
        {
            Some(label) => label,
            None => CodeLabel::fallback_for_completion(&completion, Some(language)),
        };
        if let Some(tail) = tail {
            label.text.push_str(&tail);
        }
        Some(label)
    }

    async fn label_for_symbol(
        &self,
        symbol: &Symbol,
        language: &Arc<Language>,
    ) -> Option<CodeLabel> {
        if language.name().as_ref() != "Rust" {
            return None;
        }
        RustLspAdapter.label_for_symbol(symbol, language).await
    }

    async fn initialization_options_schema(
        self: Arc<Self>,
        delegate: &Arc<dyn LspAdapterDelegate>,
        cached_binary: OwnedMutexGuard<Option<(bool, LanguageServerBinary)>>,
        cx: &mut AsyncApp,
    ) -> Option<Value> {
        let binary = self
            .get_language_server_command(
                delegate.clone(),
                None,
                LanguageServerBinaryOptions {
                    allow_path_lookup: true,
                    allow_binary_download: false,
                    pre_release: false,
                },
                cached_binary,
                cx.clone(),
            )
            .await
            .0
            .ok()?;

        let mut command = new_command(&binary.path);
        command
            .arg("--print-config-schema")
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let child = command
            .spawn()
            .map_err(|e| log::debug!("failed to spawn command {command:?}: {e}"))
            .ok()?;
        let output = child
            .output()
            .await
            .map_err(|e| log::debug!("failed to execute command {command:?}: {e}"))
            .ok()?;
        if !output.status.success() {
            return None;
        }

        serde_json::from_slice(&output.stdout)
            .map_err(|e| log::debug!("failed to parse rover-lsp's JSON schema output: {e}"))
            .ok()
    }

    fn language_ids(&self) -> HashMap<LanguageName, String> {
        HashMap::from_iter([
            (LanguageName::new_static("Rust"), "rust".to_owned()),
            (LanguageName::new_static("TOML"), "toml".to_owned()),
        ])
    }

    fn prepare_initialize_params(
        &self,
        mut original: InitializeParams,
        cx: &App,
    ) -> Result<InitializeParams> {
        let enable_lsp_tasks = ProjectSettings::get_global(cx)
            .lsp
            .get(&ROVER_SERVER_NAME)
            .is_none_or(|settings| settings.enable_lsp_tasks);

        let mut commands = vec![
            "rust-analyzer.showReferences",
            "rust-analyzer.gotoLocation",
            "rust-analyzer.triggerParameterHints",
            "rust-analyzer.rename",
        ];
        if enable_lsp_tasks {
            commands.push("rust-analyzer.runSingle");
        }
        commands.extend([
            "rover.openExternalDoc",
            "rover.toggleCargoFeature",
            "rover.configureCargoFeatures",
            "rover.triggerRefactoring",
        ]);

        let mut experimental = json!({
            "commands": {
                "commands": commands,
            },
            "rover": {
                "protocolVersion": 1,
                "customNotifications": true,
                "interactiveRefactorings": true,
            },
        });
        if enable_lsp_tasks {
            experimental["runnables"] = json!({ "kinds": ["cargo", "shell"] });
        }

        if let Some(original_experimental) = &mut original.capabilities.experimental {
            merge_json_value_into(experimental, original_experimental);
        } else {
            original.capabilities.experimental = Some(experimental);
        }

        Ok(original)
    }

    fn client_command(
        &self,
        command_name: &str,
        arguments: &[Value],
        path_style: PathStyle,
    ) -> Option<ClientCommand> {
        match command_name {
            "rust-analyzer.showReferences" | "rust-analyzer.runSingle" => {
                RustLspAdapter.client_command(command_name, arguments, path_style)
            }
            "rover.openExternalDoc" => url_argument(arguments).map(ClientCommand::OpenUrl),
            "rover.configureCargoFeatures" | "rover.triggerRefactoring" => {
                Some(ClientCommand::Custom {
                    command: command_name.to_owned(),
                    arguments: arguments.to_vec(),
                })
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{BorrowAppContext as _, TestAppContext};
    use settings::{LspSettings, SettingsStore};
    use std::cell::RefCell;

    fn client_command(command: &str, arguments: &[Value]) -> Option<ClientCommand> {
        RoverLspAdapter.client_command(command, arguments, PathStyle::Unix)
    }

    #[test]
    fn test_rover_client_command() {
        assert!(matches!(
            client_command("rust-analyzer.showReferences", &[]),
            Some(ClientCommand::ShowLocations)
        ));

        let runnable = json!({
            "label": "test tests::it_works",
            "kind": "cargo",
            "args": {
                "cwd": "/project",
                "workspaceRoot": "/project",
                "cargoArgs": ["test", "--package", "demo", "--lib"],
                "executableArgs": ["tests::it_works"],
            },
        });
        let Some(ClientCommand::ScheduleTask(template)) =
            client_command("rust-analyzer.runSingle", &[runnable])
        else {
            panic!("expected runSingle to schedule a task");
        };
        assert_eq!(template.label, "test tests::it_works");
        assert_eq!(template.command, "cargo");
        assert_eq!(template.cwd.as_deref(), Some("/project"));
        assert_eq!(&template.args[..4], ["test", "--package", "demo", "--lib"]);
        assert!(client_command("rust-analyzer.runSingle", &[]).is_none());
        assert!(client_command("rust-analyzer.runSingle", &[json!({ "label": 1 })]).is_none());

        let Some(ClientCommand::OpenUrl(url)) = client_command(
            "rover.openExternalDoc",
            &[json!("https://docs.rs/serde/1.0.0")],
        ) else {
            panic!("expected openExternalDoc to open a URL");
        };
        assert_eq!(url, "https://docs.rs/serde/1.0.0");
        let Some(ClientCommand::OpenUrl(url)) = client_command(
            "rover.openExternalDoc",
            &[json!({ "url": "https://docs.rs/rand" })],
        ) else {
            panic!("expected openExternalDoc to open a URL");
        };
        assert_eq!(url, "https://docs.rs/rand");
        assert!(client_command("rover.openExternalDoc", &[]).is_none());
        assert!(client_command("rover.openExternalDoc", &[json!(42)]).is_none());

        for name in ["rover.configureCargoFeatures", "rover.triggerRefactoring"] {
            let arguments = [json!({ "kind": "changeSignature" }), json!(3)];
            let Some(ClientCommand::Custom { command, arguments }) =
                client_command(name, &arguments)
            else {
                panic!("expected {name} to be a custom client command");
            };
            assert_eq!(command, name);
            assert_eq!(arguments, [json!({ "kind": "changeSignature" }), json!(3)]);
        }

        assert!(client_command("rover.toggleCargoFeature", &[json!("serde")]).is_none());
        assert!(client_command("rover.refreshCargo", &[]).is_none());
    }

    #[test]
    fn test_rover_language_ids() {
        let ids = RoverLspAdapter.language_ids();
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[&LanguageName::new_static("Rust")], "rust");
        assert_eq!(ids[&LanguageName::new_static("TOML")], "toml");
    }

    fn initialize_params(cx: &mut TestAppContext) -> Value {
        cx.update(|cx| {
            let mut params = InitializeParams::default();
            params.capabilities.experimental = Some(json!({
                "serverStatusNotification": true,
                "localDocs": true,
            }));
            let params = RoverLspAdapter
                .prepare_initialize_params(params, cx)
                .unwrap();
            params.capabilities.experimental.unwrap()
        })
    }

    #[gpui::test]
    fn test_rover_prepare_initialize_params(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let store = SettingsStore::test(cx);
            cx.set_global(store);
        });

        let experimental = initialize_params(cx);
        assert_eq!(experimental["serverStatusNotification"], json!(true));
        assert_eq!(experimental["localDocs"], json!(true));
        assert_eq!(
            experimental["commands"]["commands"],
            json!([
                "rust-analyzer.showReferences",
                "rust-analyzer.gotoLocation",
                "rust-analyzer.triggerParameterHints",
                "rust-analyzer.rename",
                "rust-analyzer.runSingle",
                "rover.openExternalDoc",
                "rover.toggleCargoFeature",
                "rover.configureCargoFeatures",
                "rover.triggerRefactoring",
            ])
        );
        assert_eq!(
            experimental["runnables"],
            json!({ "kinds": ["cargo", "shell"] })
        );
        assert_eq!(
            experimental["rover"],
            json!({
                "protocolVersion": 1,
                "customNotifications": true,
                "interactiveRefactorings": true,
            })
        );

        cx.update(|cx| {
            cx.update_global::<SettingsStore, _>(|store, cx| {
                store.update_user_settings(cx, |settings| {
                    settings.project.lsp.0.insert(
                        "rover".into(),
                        LspSettings {
                            enable_lsp_tasks: false,
                            ..LspSettings::default()
                        },
                    );
                });
            });
        });

        let experimental = initialize_params(cx);
        let commands = experimental["commands"]["commands"].as_array().unwrap();
        assert!(!commands.contains(&json!("rust-analyzer.runSingle")));
        assert!(commands.contains(&json!("rover.triggerRefactoring")));
        assert!(experimental.get("runnables").is_none());
        assert_eq!(experimental["rover"]["protocolVersion"], json!(1));
    }

    fn exe() -> PathBuf {
        PathBuf::from("/opt/zed/bin/zed")
    }

    fn sibling() -> PathBuf {
        PathBuf::from("/opt/zed/bin").join(BINARY_FILE_NAME)
    }

    fn source_build(root: &str, profile: &str) -> PathBuf {
        Path::new(root)
            .join("rover/target")
            .join(profile)
            .join(BINARY_FILE_NAME)
    }

    #[test]
    fn test_rover_binary_candidates_priority() {
        let shell_env = HashMap::from_iter([(
            BINARY_PATH_ENV_VAR.to_owned(),
            "/shell/rover-lsp".to_owned(),
        )]);
        let exe = exe();
        let candidates = binary_candidates(
            &shell_env,
            Some("/process/rover-lsp".into()),
            Some(&exe),
            Path::new("/work/project"),
            false,
        );
        assert_eq!(
            candidates,
            [
                PathBuf::from("/shell/rover-lsp"),
                PathBuf::from("/process/rover-lsp"),
                sibling(),
            ]
        );

        let empty_shell_env = HashMap::from_iter([(BINARY_PATH_ENV_VAR.to_owned(), String::new())]);
        let candidates = binary_candidates(
            &empty_shell_env,
            Some(OsString::new()),
            Some(&exe),
            Path::new("/work/project"),
            true,
        );
        assert_eq!(
            candidates,
            [
                sibling(),
                source_build("/work/project", "release"),
                source_build("/work/project", "debug"),
                source_build("/opt/zed/bin", "release"),
                source_build("/opt/zed/bin", "debug"),
                source_build("/opt/zed", "release"),
                source_build("/opt/zed", "debug"),
                source_build("/opt", "release"),
                source_build("/opt", "debug"),
                source_build("/", "release"),
                source_build("/", "debug"),
            ]
        );

        let candidates = binary_candidates(
            &HashMap::default(),
            Some("/same/rover-lsp".into()),
            None,
            Path::new("/same/root"),
            false,
        );
        assert_eq!(candidates, [PathBuf::from("/same/rover-lsp")]);
    }

    fn discover(
        candidates: &[&str],
        on_path: Option<&str>,
        working: &[&str],
    ) -> (Option<PathBuf>, Vec<PathBuf>) {
        let tried = RefCell::new(Vec::new());
        let found = futures::executor::block_on(find_binary(
            candidates.iter().map(PathBuf::from).collect(),
            async { on_path.map(PathBuf::from) },
            |path: PathBuf| {
                let runs = working.iter().any(|working| Path::new(working) == path);
                tried.borrow_mut().push(path);
                std::future::ready(runs)
            },
        ));
        (found, tried.into_inner())
    }

    #[test]
    fn test_rover_binary_discovery() {
        let (found, tried) = discover(
            &["/env/rover-lsp", "/zed/rover-lsp"],
            Some("/usr/bin/rover-lsp"),
            &["/env/rover-lsp", "/zed/rover-lsp", "/usr/bin/rover-lsp"],
        );
        assert_eq!(found, Some(PathBuf::from("/env/rover-lsp")));
        assert_eq!(tried, [PathBuf::from("/env/rover-lsp")]);

        let (found, tried) = discover(
            &["/env/broken", "/zed/rover-lsp"],
            Some("/usr/bin/rover-lsp"),
            &["/zed/rover-lsp", "/usr/bin/rover-lsp"],
        );
        assert_eq!(found, Some(PathBuf::from("/zed/rover-lsp")));
        assert_eq!(
            tried,
            [
                PathBuf::from("/env/broken"),
                PathBuf::from("/zed/rover-lsp")
            ]
        );

        let (found, tried) = discover(
            &["/env/broken"],
            Some("/usr/bin/rover-lsp"),
            &["/usr/bin/rover-lsp"],
        );
        assert_eq!(found, Some(PathBuf::from("/usr/bin/rover-lsp")));
        assert_eq!(
            tried,
            [
                PathBuf::from("/env/broken"),
                PathBuf::from("/usr/bin/rover-lsp")
            ]
        );

        let (found, _) = discover(&[], Some("/usr/bin/rover-lsp"), &[]);
        assert_eq!(found, None);
        let (found, tried) = discover(&["/env/broken"], None, &[]);
        assert_eq!(found, None);
        assert_eq!(tried, [PathBuf::from("/env/broken")]);
    }

    #[gpui::test]
    async fn test_rover_completion_labels(cx: &mut TestAppContext) {
        let rust = crate::language("rust", tree_sitter_rust::LANGUAGE.into());
        let item = |label: &str, kind, detail: Option<&str>, description: Option<&str>| {
            lsp::CompletionItem {
                label: label.to_owned(),
                kind: Some(kind),
                detail: description.map(str::to_owned),
                label_details: Some(lsp::CompletionItemLabelDetails {
                    detail: detail.map(str::to_owned),
                    description: description.map(str::to_owned),
                }),
                ..lsp::CompletionItem::default()
            }
        };
        let cases = [
            (
                item(
                    "area",
                    lsp::CompletionItemKind::METHOD,
                    Some("(&self)"),
                    Some("f64"),
                ),
                "area(&self) -> f64",
            ),
            (
                item(
                    "into",
                    lsp::CompletionItemKind::METHOD,
                    Some("(self) of Into<_>"),
                    Some("_"),
                ),
                "into(self) -> _ of Into<_>",
            ),
            (
                item(
                    "main",
                    lsp::CompletionItemKind::FUNCTION,
                    Some("()"),
                    Some("()"),
                ),
                "main()",
            ),
            (
                item(
                    "map",
                    lsp::CompletionItemKind::METHOD,
                    Some("(self, f: impl FnOnce(T) -> U)"),
                    Some("Option<U>"),
                ),
                "map(self, f: impl FnOnce(T) -> U) -> Option<U>",
            ),
            (
                item(
                    "HashMap",
                    lsp::CompletionItemKind::STRUCT,
                    Some(" { ... } (std::collections::HashMap)"),
                    None,
                ),
                "HashMap { ... } (std::collections::HashMap)",
            ),
            (
                item("radius", lsp::CompletionItemKind::FIELD, None, Some("f64")),
                "radius: f64",
            ),
            (
                item("shapes", lsp::CompletionItemKind::MODULE, None, None),
                "shapes",
            ),
        ];
        for (completion, expected) in cases {
            let label = RoverLspAdapter
                .label_for_completion(&completion, &rust)
                .await
                .unwrap();
            assert_eq!(label.text, expected);
            assert_eq!(
                &label.text[label.filter_range.clone()],
                completion.label,
                "{expected}"
            );
        }
        cx.run_until_parked();
    }

    #[gpui::test]
    async fn test_rover_labels_are_rust_only(cx: &mut TestAppContext) {
        let rust = crate::language("rust", tree_sitter_rust::LANGUAGE.into());
        let symbol = Symbol {
            name: "hello".to_string(),
            kind: language::SymbolKind::Function,
            container_name: None,
        };
        let label = RoverLspAdapter
            .label_for_symbol(&symbol, &rust)
            .await
            .unwrap();
        assert_eq!(label.text, "fn hello");
        assert_eq!(label.filter_range, 3..8);

        let toml = Arc::new(Language::new(
            language::LanguageConfig {
                name: "TOML".into(),
                ..Default::default()
            },
            None,
        ));
        assert!(
            RoverLspAdapter
                .label_for_symbol(&symbol, &toml)
                .await
                .is_none()
        );
        let completion = lsp::CompletionItem {
            label: "serde".to_string(),
            kind: Some(lsp::CompletionItemKind::MODULE),
            detail: Some("1.0.0".to_string()),
            ..Default::default()
        };
        assert!(
            RoverLspAdapter
                .label_for_completion(&completion, &toml)
                .await
                .is_none()
        );
        cx.run_until_parked();
    }
}
