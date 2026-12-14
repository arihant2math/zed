//! The configuration of the server: the `lsp.rover.initialization_options` of Zed, their JSON
//! schema printed by `rover-lsp --print-config-schema`, and the documents the server analyzes.

use std::collections::BTreeMap;

use camino::Utf8PathBuf;
use rover_base::experiments::RsExperiments;
use rover_base::vfs::VfsPath;
use rover_cargo::project::settings::DEFAULT_AUTO_UPDATE_DELAY_MS;
use rover_ide::refactoring::DEFAULT_LARGE_FILE_THRESHOLD;
use rover_ide::runconfig::nextest::TestRunner;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// The options the client passes in `initializationOptions`, the `lsp.rover` settings of
/// Zed.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InitializationOptions {
    /// The directory of the `cargo` and `rustc` binaries to use.
    pub toolchain_path: Option<Utf8PathBuf>,
    /// The sources of the standard library, if they are not found through the toolchain.
    pub explicit_path_to_stdlib: Option<String>,
    /// Manifests of Cargo projects to load in addition to the ones of the workspace folders.
    pub linked_projects: Vec<Utf8PathBuf>,
    pub cargo: CargoOptions,
    pub external_linter: ExternalLinterOptions,
    pub proc_macros: ProcMacrosOptions,
    /// Additional `cfg` options, `name` or `name="value"`.
    pub cfg_options: Vec<String>,
    pub inlay_hints: InlayHintsOptions,
    pub code_vision: CodeVisionOptions,
    pub rustfmt: RustfmtOptions,
    pub organize_imports: OrganizeImportsOptions,
    /// The tool the runnables of tests run with.
    pub test_runner: TestRunner,
    pub runnables: RunnablesOptions,
    /// Experimental features of the engine to turn on or off, by id.
    pub experiments: BTreeMap<String, bool>,
}

/// The external linter run by `rust-analyzer/runFlycheck` and on the fly.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinterTool {
    #[default]
    CargoCheck,
    Clippy,
}

impl LinterTool {
    pub fn title(self) -> &'static str {
        match self {
            LinterTool::CargoCheck => "Cargo Check",
            LinterTool::Clippy => "Clippy",
        }
    }
}

/// The toolchain channel the external linter runs with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum LinterChannel {
    #[default]
    Default,
    Stable,
    Beta,
    Nightly,
    Dev,
}

/// The default of `externalLinter.maxDurationMs`.
pub const DEFAULT_LINTER_MAX_DURATION_MS: u64 = 3000;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ExternalLinterOptions {
    pub tool: LinterTool,
    /// Runs the linter whenever a file is saved.
    pub run_on_the_fly: bool,
    pub channel: LinterChannel,
    pub additional_arguments: String,
    pub envs: BTreeMap<String, String>,
    /// Runs slower than this are reported once the last five runs all were.
    pub max_duration_ms: u64,
}

impl Default for ExternalLinterOptions {
    fn default() -> ExternalLinterOptions {
        ExternalLinterOptions {
            tool: LinterTool::default(),
            run_on_the_fly: true,
            channel: LinterChannel::default(),
            additional_arguments: String::new(),
            envs: BTreeMap::new(),
            max_duration_ms: DEFAULT_LINTER_MAX_DURATION_MS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ProcMacrosOptions {
    /// Expands procedural macros: function-like, derive and attribute ones.
    pub enable: bool,
    /// Expands attribute procedural macros if `enable` is set.
    pub attributes: bool,
}

impl Default for ProcMacrosOptions {
    fn default() -> ProcMacrosOptions {
        ProcMacrosOptions {
            enable: true,
            attributes: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct InlayHintsOptions {
    pub type_hints: bool,
    pub parameter_hints: bool,
    pub chaining_hints: bool,
    /// Hints marking the end of exclusive ranges, `..` shown as `..<`.
    pub range_exclusive_hints: bool,
}

impl Default for InlayHintsOptions {
    fn default() -> InlayHintsOptions {
        InlayHintsOptions {
            type_hints: true,
            parameter_hints: true,
            chaining_hints: true,
            range_exclusive_hints: true,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CodeVisionOptions {
    pub implementations: bool,
    pub references: bool,
    /// Usages of elements whose search may be slow: fields, variants, associated items.
    pub references_slow: bool,
}

impl Default for CodeVisionOptions {
    fn default() -> CodeVisionOptions {
        CodeVisionOptions {
            implementations: true,
            references: true,
            references_slow: false,
        }
    }
}

/// The Cargo features of workspace members that are enabled unless the user toggles them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CargoFeaturesOption {
    /// The `default` features, like Cargo.
    #[default]
    Default,
    /// All features.
    All,
}

/// How Cargo projects are loaded.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct CargoOptions {
    /// Reloads the Cargo projects when a `Cargo.toml` changes.
    pub auto_reload: bool,
    /// How long a `Cargo.toml` must stay unchanged before the projects are reloaded.
    pub auto_reload_delay_ms: u64,
    pub features: CargoFeaturesOption,
    /// Loads the independent workspaces nested in the workspace folders, and the workspace of
    /// an opened file that no loaded project contains.
    pub discover_workspaces: bool,
}

impl Default for CargoOptions {
    fn default() -> CargoOptions {
        CargoOptions {
            auto_reload: true,
            auto_reload_delay_ms: DEFAULT_AUTO_UPDATE_DELAY_MS,
            features: CargoFeaturesOption::default(),
            discover_workspaces: true,
        }
    }
}

/// The run and test commands of runnables.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RunnablesOptions {
    /// The Cargo profile commands build with, `--profile <name>`; Cargo's default when unset.
    pub profile: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct RustfmtOptions {
    /// Formats whole files with rustfmt instead of the formatter of the engine.
    pub use_rustfmt: bool,
    pub additional_arguments: String,
}

impl Default for RustfmtOptions {
    fn default() -> RustfmtOptions {
        RustfmtOptions {
            use_rustfmt: true,
            additional_arguments: String::new(),
        }
    }
}

/// `source.organizeImports`, the "Optimize imports" of the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct OrganizeImportsOptions {
    /// Files with more lines only lose the imports the external linter reported unused, and
    /// nothing is reordered.
    pub large_file_threshold: usize,
}

impl Default for OrganizeImportsOptions {
    fn default() -> OrganizeImportsOptions {
        OrganizeImportsOptions {
            large_file_threshold: DEFAULT_LARGE_FILE_THRESHOLD,
        }
    }
}

impl InitializationOptions {
    /// Parses the options, falling back to the defaults if they are malformed.
    pub fn parse(value: Option<&Value>) -> InitializationOptions {
        value
            .and_then(|value| {
                serde_json::from_value(value.clone())
                    .inspect_err(|error| tracing::warn!("invalid initialization options: {error}"))
                    .ok()
            })
            .unwrap_or_default()
    }

    /// The states of the experimental features of the engine set by the options: the proc macro
    /// switches followed by the explicit `experiments`, which take priority.
    pub fn experimental_features(&self) -> Vec<(&str, bool)> {
        let mut features = vec![
            (RsExperiments::PROC_MACROS, self.proc_macros.enable),
            (RsExperiments::ATTR_PROC_MACROS, self.proc_macros.attributes),
        ];
        features.extend(
            self.experiments
                .iter()
                .map(|(id, enabled)| (id.as_str(), *enabled)),
        );
        features
    }
}

fn boolean(default: bool, description: &str) -> Value {
    json!({ "type": "boolean", "default": default, "description": description })
}

fn string(description: &str) -> Value {
    json!({ "type": "string", "default": "", "description": description })
}

fn object(properties: Vec<(&str, Value)>, description: &str) -> Value {
    let properties: Map<String, Value> = properties
        .into_iter()
        .map(|(name, schema)| (name.to_owned(), schema))
        .collect();
    json!({
        "type": "object",
        "description": description,
        "properties": properties,
        "additionalProperties": false,
    })
}

/// The JSON schema of `lsp.rover.initialization_options`.
pub fn schema() -> Value {
    let mut schema = object(
        vec![
            (
                "toolchainPath",
                json!({
                    "type": ["string", "null"],
                    "default": null,
                    "description": "The directory containing the `cargo` and `rustc` binaries. Detected from rustup and PATH when null.",
                }),
            ),
            (
                "explicitPathToStdlib",
                json!({
                    "type": ["string", "null"],
                    "default": null,
                    "description": "The sources of the standard library, for toolchains not managed by rustup.",
                }),
            ),
            (
                "linkedProjects",
                json!({
                    "type": "array",
                    "items": { "type": "string" },
                    "default": [],
                    "description": "Paths to `Cargo.toml` files of projects to load in addition to the ones found in the workspace folders.",
                }),
            ),
            (
                "cargo",
                object(
                    vec![
                        (
                            "autoReload",
                            boolean(
                                true,
                                "Reloads the Cargo projects when a `Cargo.toml` changes.",
                            ),
                        ),
                        (
                            "autoReloadDelayMs",
                            json!({
                                "type": "integer",
                                "minimum": 0,
                                "default": DEFAULT_AUTO_UPDATE_DELAY_MS,
                                "description": "How long a `Cargo.toml` must stay unchanged before the Cargo projects are reloaded, in milliseconds.",
                            }),
                        ),
                        (
                            "features",
                            json!({
                                "type": "string",
                                "enum": ["default", "all"],
                                "default": "default",
                                "description": "The Cargo features of workspace members that are enabled initially: the `default` features like Cargo, or all features.",
                            }),
                        ),
                        (
                            "discoverWorkspaces",
                            boolean(
                                true,
                                "Loads the independent Cargo workspaces nested in the workspace folders (e.g. firmware next to host tools), and the workspace of an opened file that no loaded project contains.",
                            ),
                        ),
                    ],
                    "Loading of Cargo projects.",
                ),
            ),
            (
                "externalLinter",
                object(
                    vec![
                        (
                            "tool",
                            json!({
                                "type": "string",
                                "enum": ["cargoCheck", "clippy"],
                                "default": "cargoCheck",
                                "description": "The external linter.",
                            }),
                        ),
                        (
                            "runOnTheFly",
                            boolean(true, "Runs the external linter whenever a file is saved."),
                        ),
                        (
                            "channel",
                            json!({
                                "type": "string",
                                "enum": ["default", "stable", "beta", "nightly", "dev"],
                                "default": "default",
                                "description": "The toolchain channel the external linter runs with.",
                            }),
                        ),
                        (
                            "additionalArguments",
                            string("Additional arguments of `cargo check` or `cargo clippy`."),
                        ),
                        (
                            "envs",
                            json!({
                                "type": "object",
                                "additionalProperties": { "type": "string" },
                                "default": {},
                                "description": "Environment variables of the external linter.",
                            }),
                        ),
                        (
                            "maxDurationMs",
                            json!({
                                "type": "integer",
                                "minimum": 0,
                                "default": DEFAULT_LINTER_MAX_DURATION_MS,
                                "description": "A warning is shown once the last five runs of the external linter all took longer than this.",
                            }),
                        ),
                    ],
                    "The external linter reporting the diagnostics of rustc or Clippy.",
                ),
            ),
            (
                "procMacros",
                object(
                    vec![
                        (
                            "enable",
                            boolean(
                                true,
                                "Expands function-like, derive and attribute procedural macros.",
                            ),
                        ),
                        (
                            "attributes",
                            boolean(
                                true,
                                "Expands attribute procedural macros if `enable` is set.",
                            ),
                        ),
                    ],
                    "Procedural macro expansion.",
                ),
            ),
            (
                "cfgOptions",
                json!({
                    "type": "array",
                    "items": { "type": "string" },
                    "default": [],
                    "description": "Additional `cfg` options: `name` or `name=\"value\"`.",
                }),
            ),
            (
                "inlayHints",
                object(
                    vec![
                        ("typeHints", boolean(true, "Shows the types of bindings.")),
                        (
                            "parameterHints",
                            boolean(true, "Shows the names of parameters at call sites."),
                        ),
                        (
                            "chainingHints",
                            boolean(true, "Shows the types of method chains."),
                        ),
                        (
                            "rangeExclusiveHints",
                            boolean(true, "Marks the upper bound of exclusive ranges."),
                        ),
                    ],
                    "Inlay hints.",
                ),
            ),
            (
                "codeVision",
                object(
                    vec![
                        (
                            "implementations",
                            boolean(true, "Shows the number of implementations."),
                        ),
                        ("references", boolean(true, "Shows the number of usages.")),
                        (
                            "referencesSlow",
                            boolean(
                                false,
                                "Shows the number of usages of fields, variants and associated items, which may be slow to compute.",
                            ),
                        ),
                    ],
                    "Code lenses above declarations.",
                ),
            ),
            (
                "rustfmt",
                object(
                    vec![
                        (
                            "useRustfmt",
                            boolean(
                                true,
                                "Formats documents with rustfmt instead of the built-in formatter.",
                            ),
                        ),
                        (
                            "additionalArguments",
                            string("Additional arguments of rustfmt."),
                        ),
                    ],
                    "Formatting.",
                ),
            ),
            (
                "organizeImports",
                object(
                    vec![(
                        "largeFileThreshold",
                        json!({
                            "type": "integer",
                            "minimum": 0,
                            "default": DEFAULT_LARGE_FILE_THRESHOLD,
                            "description": "Files with more lines only lose the imports the external linter reported unused, and their imports are not reordered.",
                        }),
                    )],
                    "Optimize imports (`source.organizeImports`), which removes unused imports and sorts imports like rustfmt.",
                ),
            ),
            (
                "testRunner",
                json!({
                    "type": "string",
                    "enum": ["cargo", "nextest"],
                    "default": "cargo",
                    "description": "The tool the runnables of tests run with: `cargo test`, or `cargo nextest run` (doctests always run with `cargo test`).",
                }),
            ),
            (
                "runnables",
                object(
                    vec![(
                        "profile",
                        json!({
                            "type": ["string", "null"],
                            "default": null,
                            "description": "The Cargo profile runnables build with, e.g. `release` or a custom `[profile.<name>]` of the workspace. Cargo's default profile of the command when null.",
                        }),
                    )],
                    "Run, test and benchmark commands.",
                ),
            ),
            (
                "experiments",
                json!({
                    "type": "object",
                    "additionalProperties": { "type": "boolean" },
                    "default": {},
                    "description": "Experimental features to turn on or off, by id.",
                }),
            ),
        ],
        "The initialization options of rover-lsp.",
    );
    schema["$schema"] = json!("http://json-schema.org/draft-07/schema#");
    schema["title"] = json!("rover-lsp initialization options");
    schema
}

/// The TOML files of Cargo and of the toolchain, the only TOML documents the server analyzes.
pub fn is_rover_toml(path: &VfsPath) -> bool {
    match path.name() {
        "Cargo.toml" | "rust-toolchain.toml" | "rustfmt.toml" => true,
        "config.toml" => path
            .parent()
            .is_some_and(|parent| parent.name() == ".cargo"),
        _ => false,
    }
}

/// Whether the document is a TOML file the server leaves to other servers.
pub fn is_ignored_document(path: &VfsPath, language_id: Option<&str>) -> bool {
    let is_toml = language_id == Some("toml") || path.name().ends_with(".toml");
    is_toml && !is_rover_toml(path)
}
