# Rover Zed Integration & GPUI Design

This document specifies how Rover (`rover-lsp`) integrates into the Zed editor fork: binary discovery and lifecycle, settings and switching between `rover` and `rust-analyzer`, remote SSH/WSL/Docker proxying, the full standard + custom LSP protocol surface, and the GPUI UI crate (`crates/rover_ui`) covering every `defer-ui` dialog, panel, popup, banner, and status widget from `intellij-rust`.

This specification complements `rover/docs/ARCHITECTURE.md` (§6) and is the reference for the implemented integration. It was written as the plan for tasks `Z01`–`Z16` (`rover/plan/zed_tasks.json`, see §4), all of which landed; the cleanup tasks `C10`/`C11` later shrank the upstream Zed diff and split `crates/rover_ui` into the modules listed in §3.1.

---

## 1. Launching `rover-lsp` in Zed

### 1.1 Out-of-Process Architecture & Crate Boundaries

Rover runs strictly out-of-process as the standalone `rover-lsp` binary speaking Content-Length JSON-RPC 2.0 over stdio:

- `rover/` remains a self-contained Cargo workspace with zero GPUI or Zed dependency.
- Heavy semantic analysis (`RoverDb`, `DefMapService`, type inference, MIR) and out-of-process `proc-macro-srv` child pools stay isolated from Zed's GPUI render thread.
- All Zed-side UI lives in a single new workspace crate `crates/rover_ui` (`[lib] path = "src/rover_ui.rs"`), minimizing edits to upstream Zed crates so the fork rebases cleanly onto upstream Zed.

### 1.2 `RoverLspAdapter` Binary Discovery & Bundling

`RoverLspAdapter` lives in `crates/languages/src/rover.rs` with server name:

```rust
pub const ROVER_SERVER_NAME: LanguageServerName = LanguageServerName::new_static("rover");
```

Unlike `RustLspAdapter`, `RoverLspAdapter` does not download releases from GitHub. Its `LspInstaller::check_if_user_installed` resolves the `rover-lsp` executable in strict priority order (after Zed's built-in `lsp.rover.binary.path` user setting override in `LspStore`):

1. **`ROVER_LSP_PATH` environment variable**: Checked first in `delegate.shell_env()` and then `std::env::var_os("ROVER_LSP_PATH")`. Allows developers and CI to point at any local build without editing settings.
2. **Sibling binary next to the running `zed` / `remote_server` executable**:
   - `<dir_of(std::env::current_exe())>/rover-lsp` (or `rover-lsp.exe` on Windows).
   - macOS bundle layout automatically resolves `<App>.app/Contents/MacOS/rover-lsp`.
   - Both desktop Zed release bundles and Zed's `remote_server` tarball package `rover-lsp` next to the main executable, so local installs and SSH/WSL/Docker remote hosts find it with zero user configuration.
3. **Source-checkout development fallback** (debug builds / running from repo root):
   - Checks `<worktree_or_exe_ancestor>/rover/target/release/rover-lsp` then `rover/target/debug/rover-lsp` when `cfg!(debug_assertions)`.
4. **`PATH` lookup**: `delegate.which("rover-lsp".as_ref()).await`.

Every candidate is verified with `delegate.try_exec(LanguageServerBinary { path, arguments: vec!["--version".into()], env })` so broken symlinks or non-executable files fall through cleanly. If no binary is found, `fetch_latest_server_version` / `fetch_server_binary` return an actionable error (`"rover-lsp binary not found; set ROVER_LSP_PATH or lsp.rover.binary.path, or build rover-lsp"`).

Default arguments passed to `rover-lsp`: `["--stdio"]`.

### 1.3 Language Registration & Switching Between `rover` and `rust-analyzer`

#### Language & Manifest Wiring (`crates/languages/src/lib.rs`)

1. Instantiate `rover_lsp_adapter = Arc::new(rover::RoverLspAdapter)`.
2. Attach `rover_lsp_adapter` to the built-in `"Rust"` language alongside `rust_lsp_adapter` (keeping `CargoManifestProvider` and `RustContextProvider`).
3. Register `rover_lsp_adapter` for `"TOML"` via `languages.register_lsp_adapter("TOML".into(), rover_lsp_adapter.clone())` (works whether the TOML grammar extension is installed before or after startup, matching Tailwind's registration pattern).
4. Register globally via `languages.register_available_lsp_adapter(ROVER_SERVER_NAME, rover_lsp_adapter)` so users can explicitly add `"rover"` in any `language_servers` setting.
5. `RoverLspAdapter::language_ids()` maps:
   - `"Rust"` → `"rust"`
   - `"TOML"` → `"toml"`
6. **TOML file scoping in `rover-lsp`**: When `rover-lsp` receives `didOpen`/`didChange` for a document with `languageId == "toml"`, it ONLY analyzes Cargo/Rust manifests (`Cargo.toml`, `.cargo/config.toml`, `rust-toolchain.toml`, `rustfmt.toml`). Unrelated `.toml` files (e.g., `pyproject.toml`) are ignored with empty responses so `rover-lsp` coexists peacefully with `taplo` or other TOML servers.

#### Default Selection & Opt-In Switching

Two complementary mechanisms ensure `rover` runs by default without launching `rust-analyzer` simultaneously:

1. **`RustLspAdapter::is_opt_in_for`** (`crates/languages/src/rust.rs`): Returns `true` when `language.as_ref() == "Rust"`, preventing the `"..."` wildcard from auto-starting `rust-analyzer`.
2. **`assets/settings/default.json`**:
   ```json
   "languages": {
     "Rust": {
       "language_servers": ["rover", "!rust-analyzer", "..."],
       "format_on_save": "on",
       "debuggers": ["CodeLLDB"]
     },
     "TOML": {
       "language_servers": ["rover", "..."]
     }
   }
   ```

To switch back to `rust-analyzer` in user or project `.zed/settings.json`:

```json
{
  "languages": {
    "Rust": { "language_servers": ["rust-analyzer", "!rover", "..."] },
    "TOML": { "language_servers": ["!rover", "..."] }
  }
}
```

#### `lsp.rover` Configuration & Schema

`RoverLspAdapter::initialization_options_schema` runs `rover-lsp --print-config-schema` (matching `RustLspAdapter`'s schema hook) so Zed's `settings.json` provides full autocomplete and validation for:

```json
{
  "lsp": {
    "rover": {
      "enable_lsp_tasks": true,
      "initialization_options": {
        "toolchainPath": null,
        "explicitPathToStdlib": null,
        "linkedProjects": [],
        "externalLinter": {
          "tool": "cargoCheck",
          "runOnTheFly": false,
          "channel": "default",
          "additionalArguments": "",
          "envs": {}
        },
        "procMacros": { "enable": true, "attributes": true },
        "cfgOptions": [],
        "inlayHints": {
          "typeHints": true,
          "parameterHints": true,
          "chainingHints": true,
          "rangeExclusiveHints": true
        },
        "codeVision": {
          "implementations": true,
          "references": true,
          "referencesSlow": false
        },
        "rustfmt": { "useRustfmt": true, "additionalArguments": "" },
        "experiments": {}
      }
    }
  }
}
```

### 1.4 Workspace & Project Model Handshake

1. **Workspace Root Discovery**: Zed's existing `CargoManifestProvider` (`crates/languages/src/rust.rs`) walks ancestors from any opened `.rs` or `Cargo.toml` file to locate the outermost `Cargo.toml`, launching one `rover-lsp` instance per Cargo workspace root (or per worktree root when no `Cargo.toml` exists yet).
2. **`initialize` Request**:
   - `RoverLspAdapter::prepare_initialize_params` merges `experimental` client capabilities:
     - `experimental.serverStatusNotification = true` (already sent by `crates/lsp/src/lsp.rs`)
     - `experimental.localDocs = true` (already sent by `crates/lsp/src/lsp.rs`)
     - `experimental.commands.commands`:
       - `"rust-analyzer.showReferences"`
       - `"rust-analyzer.gotoLocation"`
       - `"rust-analyzer.triggerParameterHints"`
       - `"rust-analyzer.rename"`
       - `"rust-analyzer.runSingle"` (when `enable_lsp_tasks` is true)
       - `"rover.openExternalDoc"`
       - `"rover.toggleCargoFeature"`
       - `"rover.configureCargoFeatures"`
       - `"rover.triggerRefactoring"`
     - `experimental.runnables = { "kinds": ["cargo", "shell"] }` (when `enable_lsp_tasks` is true)
     - `experimental.rover = { "protocolVersion": 1, "customNotifications": true, "interactiveRefactorings": true }`
   - `initializationOptions` passes the merged `lsp.rover.initialization_options` JSON object.
3. **`initialized` Notification → Asynchronous Workspace Sync**:
   - `rover-lsp` discovers the Rust toolchain (`RsToolchainProvider`), discovers Cargo manifests from `workspaceFolders` + `linkedProjects`, runs `CargoSyncTask` (`cargo metadata`, `rustc --version --verbose`, stdlib resolution), builds `CrateGraph`, `DefMap`, and two-phase macro expansions.
   - Reports progress via LSP `$/progress` (`workDoneProgress`) and health via `experimental/serverStatus`.
   - Emits `rover/bannerState` if no toolchain, no stdlib, or no `Cargo.toml` is found.
   - Emits `rover/cargoProjectsChanged` once the workspace model is ready (and on every subsequent refresh/feature toggle).
4. **Live Synchronization**:
   - `workspace/didChangeWorkspaceFolders`, `workspace/didChangeConfiguration`, and `workspace/didChangeWatchedFiles` (glob watchers registered dynamically for `**/Cargo.toml`, `**/Cargo.lock`, `**/rust-toolchain`, `**/rust-toolchain.toml`, `**/.cargo/config.toml`, `**/build.rs`, `**/*.rs`) incrementally update `CargoProjectsService` and `RoverDb`.
5. **Runnables Source Generalization**:
   - `ContextProvider` (`crates/language/src/task_context.rs`) adds `fn lsp_task_sources(&self) -> Vec<LanguageServerName>` defaulting to `self.lsp_task_source().into_iter().collect()`.
   - `RustContextProvider` overrides `lsp_task_sources()` to return `vec![ROVER_SERVER_NAME, SERVER_NAME]`.
   - `Editor::lsp_task_sources` (`crates/editor/src/runnables.rs`) iterates all returned server names, querying whichever Rust server is active for the buffer and has `enable_lsp_tasks == true`.

### 1.5 Remote Development (SSH / WSL / Docker)

In Zed's remote architecture, `remote_server` (`crates/remote_server/src/headless_project.rs`) hosts `HeadlessProject` + `LocalLspStore`, which runs `languages::init(...)` and spawns `rover-lsp` **on the remote host** next to `remote_server`:

- Remote toolchains, `cargo`, `rustc`, `rustup`, `evcxr`, and proc-macro shared libraries execute natively on the remote host (no path translation or WSL JVM bridge needed).
- Standard LSP 3.17 requests and Zed's existing Rust extensions (`rust-analyzer/expandMacro`, `experimental/parentModule`, `experimental/externalDocs`, `experimental/runnables`, `rust-analyzer/{run,cancel,clear}Flycheck`, `experimental/serverStatus`) already have dedicated `proto::*` definitions in `crates/proto` and work automatically once `crates/editor/src/rust_analyzer_ext.rs` and `crates/project/src/lsp_store/rust_analyzer_ext.rs` accept both `ROVER_SERVER_NAME` and `RUST_ANALYZER_NAME`.
- **Generic Remote Custom LSP Proxy**: Rather than adding 30 separate protobuf messages for every `rover/*` endpoint, Rover uses ONE generic proxy pair in `crates/proto`:
  - `crates/proto/proto/lsp.proto`:
    ```protobuf
    message LspExtCustomRequest {
      uint64 project_id = 1;
      uint64 language_server_id = 2;
      string method = 3;
      string params_json = 4;
      bool is_notification = 5;
    }

    message LspExtCustomResponse {
      string result_json = 1;
    }

    message CustomNotification {
      string method = 1;
      string params_json = 2;
    }
    ```
  - `crates/proto/proto/zed.proto`: `Envelope.payload` carries `LspExtCustomRequest lsp_ext_custom_request = 507;` and `LspExtCustomResponse lsp_ext_custom_response = 508;`.
  - `crates/proto/proto/lsp.proto` (`UpdateLanguageServer.variant`): `CustomNotification custom_notification = 13;`.
  - `crates/lsp/src/lsp.rs`: `LanguageServer::request_raw(&self, method: &str, params: serde_json::Value, timeout: Duration)` (returning `LspRequestFuture<serde_json::Value>`), `notify_raw(&self, method: &str, params: serde_json::Value)`, and `on_raw_notification(&self, method: &'static str, callback)`.
  - `crates/project/src/lsp_store/rover_ext.rs`:
    - `LspStore::request_custom<R>(&self, server_id, params, cx)` dispatches locally to `server.request_raw(...)` on `LocalLspStore`, or sends `proto::LspExtCustomRequest` to `upstream_client` on `RemoteLspStore` (handled by `LocalLspStore::handle_lsp_ext_custom_request` on `remote_server`).
    - `LspStore::notify_custom<N>(&self, server_id, params, cx)` dispatches locally or with `is_notification: true`.
    - `rover_ext::register_notifications(lsp_store, language_server)` registers listeners for all server→client `rover/*` notifications and emits `LspStoreEvent::LanguageServerUpdate { variant: CustomNotification { method, params_json } }`, which `HeadlessProject` already forwards via `proto::UpdateLanguageServer`!
- **Atomic Remote Edits**: Any `rover/*` action that mutates files/buffers (`rover/refactoring/apply`, `rover/joinLines`, `rover/moveStatement`, `rover/surroundWith/apply`, `rover/ssr/replace`, `rover/createFile`, `rover/createCrate`) applies its `lsp::WorkspaceEdit` by sending a standard LSP `workspace/applyEdit` request from `rover-lsp` to `LocalLspStore::on_lsp_workspace_edit` (already wired for local + remote CRDT buffer sync + file create/rename/delete + undo history!), returning metadata (`nextSelection`, `linkedEditRanges`, `conflicts`, `warnings`) in the custom JSON response.

---

## 2. LSP Protocol Surface

### 2.1 Standard LSP 3.17 Features

| Standard LSP Method | Rover Provider (`rover-ide` / `rover-toml`) | Zed Consumer / Notes |
|---|---|---|
| `textDocument/publishDiagnostics` & `textDocument/diagnostic` | 14 annotators, 70+ inspections, TOML inspections, external linter (`cargo check`/`clippy` with `source = "rustc"`) | `RoverLspAdapter::disk_based_diagnostic_sources() = ["rustc"]`, `disk_based_diagnostics_progress_token() = Some("rust-analyzer/flycheck")`; `process_diagnostics` & `diagnostic_message_to_markdown` delegate to `RustLspAdapter` |
| `textDocument/completion` & `completionItem/resolve` | Rust & TOML completion contributors, auto-import `additionalTextEdits`, snippets, postfix & live templates | `RoverLspAdapter::label_for_completion` delegates to `RustLspAdapter::label_for_completion` (Rust signature syntax highlighting) |
| `textDocument/hover` | `RsDocumentationProvider`, inferred + coerced type display, TOML crate/feature docs | Zed Hover Popover |
| `textDocument/signatureHelp` | `RsParameterInfoHandler`, `RsGenericParameterInfoHandler`, `RsStructLiteralParameterInfoHandler` | Zed Signature Help popup |
| `textDocument/definition`, `declaration`, `typeDefinition`, `implementation`, `references` | `resolve2`, `RsImplsLineMarkerProvider`, `RsTraitItemImplLineMarkerProvider`, `FindUsages`, TOML ↔ Rust cross-refs | Zed Go to Definition / Type Def / Impl / References |
| `textDocument/documentHighlight` | `RsHighlightExitPointsHandler`, `RsHighlightErrorTargetHandler`, read/write symbol highlights | Zed Document Highlights |
| `textDocument/documentSymbol` | `RsStructureViewModel` (nested modules, structs, enums, traits, impls, fns, consts, macro-expanded filter) | Zed Outline Panel, Outline Modal, Breadcrumbs |
| `workspace/symbol` | `RsNamedElementIndex` + `RsGotoClassContributor` / `RsGotoSymbolContributor` | Zed Project Symbols Modal (`RoverLspAdapter::label_for_symbol`, delegating to `RustLspAdapter`) |
| `textDocument/codeAction` & `codeAction/resolve` | 88 quick fixes, 70+ intentions, `source.organizeImports` (`RsImportOptimizer`), non-interactive refactorings, plus `command`-backed triggers (`rover.triggerRefactoring`) for interactive GPUI modals | Zed Code Actions menu + quick-fix lightbulb |
| `textDocument/codeLens` & `codeLens/resolve` | `RsImplementationsCodeVisionProvider` (`N implementations`), `RsReferenceCodeVisionProvider` (`N usages`), `CargoFeatureLineMarkerProvider` (`[✓] feat` / `[ ] feat` + `Configure features`), `CargoCrateDocLineMarkerProvider` (`Docs`), recursive-call / runnable lenses | Zed Code Lens (`crates/editor/src/code_lens.rs`) |
| `textDocument/inlayHint` & `inlayHint/resolve` | `RsInlayTypeHintsProvider`, `RsChainMethodTypeHintsProvider`, `RsInlayParameterHintsProvider`, `RsInlayValueHintsProvider` (range exclusive `..=`) | Zed Inlay Hints cache |
| `textDocument/formatting`, `rangeFormatting` | `Rustfmt` / Rover `RsFormattingModelBuilder` | Zed Format Document / Format Selection / Format on Save |
| `textDocument/onTypeFormatting` | `RsTypedHandler`, `RsEnterHandler` (doctest `/// ` continuation), `RsEnterInLineCommentHandler`, `RsEnterInStringLiteralHandler`, `RustRawLiteralHashesBalancer`, `RsAngleBraceHandlers`, `RsBraceHandlers`, `RsQuoteHandler` | Zed `trigger_on_type_formatting` (triggers on `\n`, `.`, `=`, `>`, `#`, `"`, `{`, `;`, `:`) |
| `textDocument/prepareRename` & `textDocument/rename` | `RsRenameProcessor` + `RsDirectoryRenameProcessor` (renames file/dir + `mod` decls + references) | Zed Rename (`F2`) |
| `textDocument/foldingRange` | `RsFoldingBuilder` (blocks, imports, comments, doc comments, match arms, custom regions) | Zed Folding |
| `textDocument/selectionRange` | `RsBlockSelectionHandler`, `RsFieldLikeSelectionHandler`, `RsGroupSelectionHandler`, `RsListSelectionHandler`, `RsMacroCallSelectionHandler`, `RsStringLiteralSelectionHandler` | Invoked by `rover_ui` Expand/Shrink Selection actions via `request_custom("textDocument/selectionRange", ...)` |
| `textDocument/semanticTokens/full` | `RsHighlighter` + `RsColor` annotators | Aligned with `crates/grammars/src/rust/semantic_token_rules.json` (§2.4) |
| `textDocument/linkedEditingRange` | Local binding / `RsInPlaceVariableIntroducer` occurrence groups | Zed `LinkedEditingRanges` |
| `textDocument/documentLink` | `Cargo.toml` crate/path links, `mod` declarations, doc links | Zed clickable links |
| `textDocument/prepareCallHierarchy`, `callHierarchy/incomingCalls`, `outgoingCalls` | `RsCallHierarchyProvider` | Zed Call Hierarchy |
| `workspace/executeCommand` | Server-side commands (`rover.toggleCargoFeature`, `rover.refreshCargo`) | Zed `execute_lsp_command` |

### 2.2 Reused `rust-analyzer` / `experimental/*` Extensions

`rover-lsp` implements Zed's already-wired Rust extension methods with **identical method names and JSON wire shapes** (matching `crates/project/src/lsp_store/lsp_ext_command.rs` and `rust_analyzer_ext.rs`):

1. **`rust-analyzer/expandMacro`** (Request):
   - Params: `{ textDocument: TextDocumentIdentifier, position: Position }`
   - Result: `Option<{ name: string, expansion: string }>` (recursive expansion, formatted)
   - Feeds Zed's existing `editor::ExpandMacroRecursively` action.
2. **`experimental/parentModule`** (Request):
   - Params: `TextDocumentPositionParams`
   - Result: `GotoDefinitionResponse` (`Location[] | LocationLink[]`)
   - Feeds Zed's existing `editor::GoToParentModule` action (also handles `Cargo.toml` → workspace `Cargo.toml`).
3. **`experimental/externalDocs`** (Request):
   - Params: `TextDocumentPositionParams`
   - Result: `{ web?: string, local?: string }`
   - Feeds Zed's existing `editor::OpenDocs` action.
4. **`experimental/runnables`** (Request):
   - Params: `{ textDocument: TextDocumentIdentifier, position?: Position }`
   - Result: `Runnable[]` where `Runnable = { label: string, location?: LocationLink, kind: "cargo" | "shell", args: CargoRunnableArgs | ShellRunnableArgs }`
   - Backed by `rover-ide::runconfig` (`CargoExecutableRunConfigurationProducer`, `CargoTestRunConfigurationProducerBase`, doctests, benches). Feeds Zed's gutter play icons and Tasks modal.
5. **`rust-analyzer/runFlycheck`** (Notification: `{ textDocument?: TextDocumentIdentifier }`), **`rust-analyzer/cancelFlycheck`** (`()`), **`rust-analyzer/clearFlycheck`** (`()`):
   - Runs/cancels/clears `rover-cargo`'s configured external linter (`cargo check` or `cargo clippy`), publishing progress under token `"rust-analyzer/flycheck"`.
6. **`experimental/serverStatus`** (Server → Client Notification):
   - Params: `{ health: "ok" | "warning" | "error", quiescent?: boolean, message?: string }`
   - Feeds Zed's `LspButton` health indicator.

#### Client Commands (`RoverLspAdapter::client_command`)

`crates/language/src/language.rs` extends `ClientCommand` with two lightweight variants (alongside existing `ShowLocations` and `ScheduleTask`):

```rust
pub enum ClientCommand {
    ShowLocations,
    ScheduleTask(task::TaskTemplate),
    OpenUrl(String),
    Custom { command: String, arguments: Vec<serde_json::Value> },
}
```

`RoverLspAdapter::client_command` handles:
- `"rust-analyzer.showReferences"` → `ClientCommand::ShowLocations`
- `"rust-analyzer.runSingle"` → `ClientCommand::ScheduleTask(runnable_to_task_template(...))`
- `"rover.openExternalDoc"` → `ClientCommand::OpenUrl(url)` (used by `CargoCrateDocLineMarkerProvider` code lenses)
- `"rover.triggerRefactoring"` → `ClientCommand::Custom` (dispatched to `rover_ui` to open the corresponding GPUI modal)
- `"rover.configureCargoFeatures"` → `ClientCommand::Custom` (opens the `Configure features` quick-pick in `rover_ui`)
- `"rover.toggleCargoFeature"` → NOT intercepted as a client command; falls through to standard `workspace/executeCommand` on `rover-lsp` so clicking `[✓] feat` toggles immediately!

### 2.3 Custom `rover/*` LSP Requests & Notifications

All custom requests use `camelCase` JSON fields and flow through `LspStore::request_custom` / `notify_custom` (local + remote proxy).

#### A. Macro Expansion

- **`rover/expandMacro`** (Request)
  - Params: `{ textDocument: TextDocumentIdentifier, position: Position, recursive: boolean, step?: number }`
  - Result:
    ```json
    {
      "title": "First level expansion of foo!",
      "macroName": "foo",
      "macroKind": "macroCall" | "derive" | "attribute",
      "expansion": "fn generated() {}",
      "canExpandFurther": true,
      "error": null
    }
    ```
  - Supports both single-step (`recursive: false`, `step: 1..N`) and full recursive (`recursive: true`) expansion with formatted Rust output and structured `GetMacroExpansionError` reporting.

#### B. Navigation, Type Inspection & Editing Actions

- **`rover/gotoSuper`** (Request)
  - Params: `TextDocumentPositionParams`
  - Result: `{ locations: LocationLink[] }`
  - Navigates from impl method/type/const → trait declaration, module → parent module, or crate `Cargo.toml` → workspace `Cargo.toml`.

- **`rover/expressionType`** (Request)
  - Params: `{ textDocument: TextDocumentIdentifier, position: Position, selection?: Range }`
  - Result:
    ```json
    {
      "expressions": [
        {
          "range": { "start": { "line": 3, "character": 8 }, "end": { "line": 3, "character": 15 } },
          "text": "foo.bar",
          "ty": "String",
          "coercedTy": "&str",
          "derefTy": "str"
        }
      ]
    }
    ```
  - Backed by `RsExpressionTypeProvider`.

- **`rover/joinLines`** (Request)
  - Params: `{ textDocument: TextDocumentIdentifier, ranges: Range[] }`
  - Result: `{ applied: boolean, selection?: Range }` (mutates via `workspace/applyEdit`)

- **`rover/moveStatement`** (Request)
  - Params: `{ textDocument: TextDocumentIdentifier, selection: Range, direction: "up" | "down" | "left" | "right" }`
  - Result: `{ applied: boolean, selection?: Range }` (mutates via `workspace/applyEdit`; covers `RsStatementUpDownMover`, `RsItemUpDownMover`, `RsMatchArmUpDownMover`, `RsCommaListElementUpDownMover`, `RsMoveLeftRightHandler`)

- **`rover/smartEnter`** (Request)
  - Params: `{ textDocument: TextDocumentIdentifier, position: Position }`
  - Result: `{ applied: boolean, position?: Position }` (backed by `RsSmartEnterProcessor`)

- **`rover/surroundWith/list`** (Request)
  - Params: `{ textDocument: TextDocumentIdentifier, selection: Range }`
  - Result: `{ items: [{ id: string, label: string, category: "expression" | "statement" }] }`

- **`rover/surroundWith/apply`** (Request)
  - Params: `{ textDocument: TextDocumentIdentifier, selection: Range, surrounderId: string }`
  - Result: `{ applied: boolean, selection?: Range }` (mutates via `workspace/applyEdit`)

- **`rover/pasteTransform`** (Request)
  - Params: `{ textDocument: TextDocumentIdentifier, range: Range, pastedText: string, mode: "auto" | "jsonToStruct" | "autoImport" }`
  - Result: `{ applied: boolean, kind?: "jsonToStruct" | "autoImport" }` (backed by `RsConvertJsonToStructCopyPasteProcessor` and `RsImportCopyPasteProcessor`)

- **`rover/shareInPlayground`** (Request)
  - Params: `{ textDocument: TextDocumentIdentifier, selection?: Range, execute: boolean }`
  - Result:
    - When `execute: false`: `{ codePreview: string, hasSelection: boolean, channel: "stable" | "beta" | "nightly", edition: string }`
    - When `execute: true`: `{ url: string }` (posts gist to `play.rust-lang.org/meta/gist/` and returns full playground URL)

#### C. File, Crate & New Project Generation

- **`rover/createFile`** (Request)
  - Params: `{ directoryUri: DocumentUri, name: string, attachToModule: boolean }`
  - Result: `{ createdUri?: DocumentUri, validationError?: string }` (backed by `RsCreateFileAction`)

- **`rover/createCrate`** (Request)
  - Params: `{ parentDirectoryUri: DocumentUri, crateName: string, binary: boolean, validateOnly: boolean }`
  - Result: `{ valid: boolean, error?: string, createdManifestUri?: DocumentUri }` (validates via `RsPackageNameValidator` + existing-dir check; creates crate and updates workspace members)

- **`rover/newProject/templates`** (Request)
  - Params: `{}`
  - Result:
    ```json
    {
      "templates": [
        { "id": "bin", "name": "Binary (application)", "kind": "generic", "isDefault": true, "url": null },
        { "id": "lib", "name": "Library", "kind": "generic", "isDefault": true, "url": null },
        { "id": "proc-macro", "name": "Procedural Macro", "kind": "custom", "isDefault": true, "url": "https://github.com/intellij-rust/rust-procmacro-quickstart-template" },
        { "id": "wasm-pack", "name": "WebAssembly Lib", "kind": "custom", "isDefault": true, "url": "https://github.com/rustwasm/wasm-pack-template" }
      ],
      "cargoGenerateInstalled": true,
      "detectedToolchain": "/home/user/.cargo/bin"
    }
    ```

- **`rover/newProject/validate`** (Request)
  - Params: `{ parentDir: string, projectName: string, templateId: string, customUrl?: string, toolchainPath?: string }`
  - Result: `{ valid: boolean, error?: string, needInstallCargoGenerate: boolean }`

- **`rover/newProject/create`** (Request)
  - Params: `{ parentDir: string, projectName: string, templateId: string, customUrl?: string, toolchainPath?: string }`
  - Result: `{ createdPath: string }`

- **`rover/newProject/installCargoGenerate`** (Request)
  - Params: `{ toolchainPath?: string }`
  - Result: `{ success: boolean, stderr?: string }`

#### D. Two-Phase Interactive Refactorings

All interactive refactorings share a unified 3-request lifecycle (`prepare` → optional live `validate` → `apply`):

- **`rover/refactoring/prepare`** (Request)
  - Params:
    ```json
    {
      "kind": "changeSignature" | "extractFunction" | "inline" | "moveItems" | "moveFiles"
            | "extractTrait" | "extractStructFields" | "generateConstructor"
            | "generateGetter" | "generateSetter" | "implementMembers"
            | "introduceVariable" | "introduceConstant" | "introduceParameter",
      "textDocument": { "uri": "file:///..." },
      "selection": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 0 } },
      "fileUris": []
    }
    ```
  - Result: `{ sessionId: string, data: RefactoringPrepareData }` (or `{ error: string }` if not applicable), where `RefactoringPrepareData` is a tagged enum (`"kind"`):
    - **`changeSignature`**: `{ name, visibility, allowsVisibilityChange, visibilityHints: ["", "pub", "pub(crate)", "pub(super)"], returnType, isAsync, isUnsafe, parameters: [{ oldIndex: number | null, pattern: string, ty: string, defaultValue: string }], signaturePreview: string }`
    - **`extractFunction`**: `{ suggestedName, visibility: "private" | "public", parameters: [{ id, name, ty, selected, isMutable }], signaturePreview }`
    - **`inline`**: `{ symbolKind: "function" | "method" | "typeAlias" | "variable" | "constant", name, occurrencesCount: number, isWritable: boolean, invokedOnReference: boolean, allowInlineThisOnly: boolean, allowKeepDeclaration: boolean }`
    - **`moveItems`**: `{ sourceFilePath, suggestedTargetPath, nodes: [{ id, label, kind, iconKind, isHelperGroup: boolean, selected: boolean, children: [...] }] }`
    - **`moveFiles`**: `{ files: [{ uri, name, isDirectory }], initialTargetDir: string, hasOwningModule: boolean }`
    - **`extractTrait`**: `{ suggestedName, members: [{ id, label, iconKind, selected: boolean }] }`
    - **`extractStructFields`**: `{ suggestedName }`
    - **`memberChooser`** (for `generateConstructor` / `generateGetter` / `generateSetter` / `implementMembers`): `{ title, parentName, parentIconKind, allowEmptySelection: boolean, members: [{ id, label, iconKind, selectedByDefault: boolean }] }`
    - **`expressionChooser`** (for `introduceVariable` / `introduceConstant` / `introduceParameter`): `{ step: "targetExpression" | "occurrences" | "scope" | "enclosingFunction", title, candidates: [{ id, label, highlightRange: Range }] }`

- **`rover/refactoring/validate`** (Request)
  - Params: `{ sessionId: string, input: RefactoringUserInput }`
  - Result: `{ valid: boolean, error?: string, signaturePreview?: string, warning?: string }`
  - Used for live validation and signature preview in Change Signature, Extract Function, Extract Trait, Move Items, and Move Files (e.g., checking whether target directory has an owning module).

- **`rover/refactoring/apply`** (Request)
  - Params: `{ sessionId: string, input: RefactoringUserInput, forceIgnoreConflicts?: boolean }`
  - Result:
    ```json
    {
      "status": "applied" | "needsStep" | "conflicts" | "error",
      "nextStep": null,
      "conflicts": ["Function `foo` is private and will become inaccessible from `bar.rs`"],
      "nextSelection": { "uri": "file:///...", "range": { ... } },
      "linkedEditRanges": [{ "start": { ... }, "end": { ... } }],
      "error": null
    }
    ```
  - When `status == "needsStep"` (e.g., Introduce Variable picked expression → now choose All vs Single occurrence, or Introduce Constant picked expression → choose insertion scope), `nextStep` carries the next `RefactoringPrepareData` without restarting the session.
  - When `status == "applied"`, `rover-lsp` has already emitted `workspace/applyEdit` for atomic undoable application; if `linkedEditRanges` is non-empty, `rover_ui` starts in-place linked rename at `nextSelection` (replacing `RsInPlaceVariableIntroducer`).

- **`rover/suggestedRefactoring/apply`** (Request)
  - Params: `{ id: string, newParameterValues: [{ paramName: string, expression: string }] }`
  - Result: `{ applied: boolean, error?: string }`

#### E. Cargo Workspace, Features, Linter & Toolchain

- **`rover/cargo/workspace`** (Request: `{}`)
  - Result:
    ```json
    {
      "projects": [
        {
          "manifestPath": "/path/to/Cargo.toml",
          "presentableName": "my-workspace",
          "status": { "kind": "upToDate" | "needsUpdate" | "updateFailed", "reason": null },
          "rootPackage": {
            "id": "...", "name": "my-app", "manifestPath": "...",
            "targets": [{ "name": "my-app", "kind": "bin" | "lib" | "test" | "bench" | "exampleBin" | "exampleLib" | "customBuild", "crateRoot": "...", "launchCommand": "run" }],
            "features": [{ "name": "default", "state": "enabled" | "disabled", "deps": ["serde"] }]
          },
          "workspaceMembers": [ /* same Package shape */ ]
        }
      ]
    }
    ```
- **`rover/cargo/refresh`** (Request: `{ manifestPath?: string }` → `{ started: boolean }`)
- **`rover/cargo/attach`** (Request: `{ manifestPath: string }` → `{ attached: boolean, error?: string }`)
- **`rover/cargo/detach`** (Request: `{ manifestPath: string }` → `{ detached: boolean }`)
- **`rover/cargo/modifyFeatures`** (Request: `{ manifestPath: string, packageId: string, features: string[], state: "enabled" | "disabled" }` → `{ applied: boolean }`)
- **`rover/cargo/runTarget`** (Request: `{ manifestPath: string, packageName: string, targetName: string, targetKind: string }` → `Runnable`)
- **`rover/linter/status`** (Request: `{}` → `{ tool: "cargoCheck" | "clippy", runOnTheFly: boolean, inProgress: boolean, lastDurationMs?: number }`)
- **`rover/linter/configure`** (Request: `{ tool?: "cargoCheck" | "clippy", runOnTheFly?: boolean }` → `{ tool, runOnTheFly }`)
- **`rover/toolchain/configure`** (Request: `{ toolchainPath?: string, explicitPathToStdlib?: string }` → `{ valid: boolean, error?: string }`)

#### F. Structural Search & Replace (SSR)

- **`rover/ssr/predefined`** (Request: `{}` → `{ templates: [{ id, name, searchPattern, replacePattern? }] }`)
- **`rover/ssr/search`** (Request: `{ searchPattern: string, scope: "workspace" | "currentFile", textDocument?: TextDocumentIdentifier }` → `{ matches: [{ id, uri, range, previewLine, lineNumber }], parseError?: string }`)
- **`rover/ssr/replace`** (Request: `{ searchPattern: string, replacePattern: string, matchIds: string[] }` → `{ replacedCount: number, parseError?: string }` — applies via `workspace/applyEdit`)

#### G. Evcxr Rust REPL Console

- **`rover/console/start`** (Request: `{ manifestPath?: string }` → `{ sessionId: string, evcxrInstalled: boolean, error?: string }`)
- **`rover/console/eval`** (Request: `{ sessionId: string, code: string }` → `{ accepted: boolean }`)
- **`rover/console/stop`** (Request: `{ sessionId: string }` → `{ stopped: boolean }`)
- **`rover/console/restart`** (Request: `{ sessionId: string }` → `{ sessionId: string }`)
- **`rover/console/variables`** (Request: `{ sessionId: string }` → `{ items: [{ name, kind, detail, typeText, children: [...] }] }`)
- **`rover/console/complete`** (Request: `{ sessionId: string, code: string, position: Position }` → `CompletionList`)

#### H. Server → Client Custom Notifications (`UpdateLanguageServer::CustomNotification`)

| Method | Params JSON | Consumer in `crates/rover_ui` |
|---|---|---|
| `rover/cargoProjectsChanged` | `{ projectCount: number }` | `CargoPanel` re-fetches `rover/cargo/workspace`; `RoverNotificationBanner` re-evaluates |
| `rover/bannerState` | `{ banners: [{ kind: "noCargoProjects" \| "fileNotInCargoProject" \| "noRustToolchain" \| "noAttachedStdlib", uri?: string, message: string }] }` | `RoverNotificationBanner` |
| `rover/linterStatus` | `{ tool: "cargoCheck" \| "clippy", runOnTheFly: boolean, inProgress: boolean, lastDurationMs?: number, slowRunWarning: boolean }` | `RoverLinterStatusItem` & slow-run warning popover |
| `rover/suggestedRefactoring` | `{ uri: string, range: Range, id: string, kind: "rename" \| "changeSignature", label: string, oldSignature: string, newSignature: string, newParameters: [{ name: string, ty: string }] }` (or `{ uri, cleared: true }`) | `SuggestedRefactoringPopup` |
| `rover/consoleOutput` | `{ sessionId: string, stream: "stdout" \| "stderr" \| "system", text: string, executionFinished?: { success: boolean } }` | `RustReplPanel` |

### 2.4 Semantic Token Legend Alignment (`RsColor` ↔ `semantic_token_rules.json`)

`rover-lsp` advertises a semantic token legend whose names match `crates/grammars/src/rust/semantic_token_rules.json` (plus minimal additive rules for `intellij-rust`-specific highlights):

| `RsColor` (`rover-base`) | LSP `tokenType` | LSP `tokenModifiers` | Theme Style (`semantic_token_rules.json`) |
|---|---|---|---|
| `VARIABLE` / `MUT_BINDING` | `variable` | `[]` / `["mutable"]` | default / underlined-or-accent via `mutable` modifier |
| `PARAMETER` / `MUT_PARAMETER` | `parameter` | `[]` / `["mutable"]` | `variable.parameter` |
| `SELF_PARAMETER` | `selfKeyword` | `[]` | `variable.special` |
| `FIELD` | `property` | `[]` | `property` |
| `CONSTANT` / `CONST_PARAMETER` | `const` / `constParameter` | `["constant"]` | `constant` |
| `STATIC` / `MUT_STATIC` | `static` | `[]` / `["mutable"]` | `constant` |
| `FUNCTION` / `FUNCTION_CALL` | `function` | `["declaration"]` / `[]` | `function` |
| `METHOD` / `METHOD_CALL` | `method` | `["declaration"]` / `[]` | `function.method` |
| `ASSOC_FUNCTION` / `ASSOC_FUNCTION_CALL` | `method` | `["static", "declaration"]` / `["static"]` | `function.method` |
| `MACRO` | `macro` / `procMacro` | `[]` | `function` |
| `LIFETIME` | `lifetime` | `[]` | `lifetime` |
| `TYPE_PARAMETER` | `typeParameter` | `[]` | `type` |
| `PRIMITIVE_TYPE` | `builtinType` | `[]` | `type` |
| `STRUCT` / `UNION` / `ENUM` / `TRAIT` / `TYPE_ALIAS` | `struct` / `union` / `enum` / `interface` / `typeAlias` | `[]` | `type` |
| `ENUM_VARIANT` | `enumMember` | `[]` | `variant` / `constant` |
| `CRATE` / `MODULE` | `namespace` | `["crateRoot"]` / `[]` | `type` / `module` |
| `KEYWORD` / `KEYWORD_UNSAFE` | `keyword` | `[]` / `["unsafe"]` | `keyword` |
| `ATTRIBUTE` | `attribute` / `builtinAttribute` | `[]` | `attribute`, `decorator` |
| `VALID_STRING_ESCAPE` / `INVALID_STRING_ESCAPE` | `escapeSequence` / `invalidEscapeSequence` | `[]` | `string.escape` |
| `FORMAT_PARAMETER` / `FORMAT_SPECIFIER` | `formatSpecifier` | `[]` | `string.special` |
| `DOC_COMMENT` / `DOC_HEADING` / `DOC_LINK` / `DOC_CODE` | `comment` | `["documentation"]`, `["docHeading"]`, `["docLink"]`, `["docCode"]` | `comment.doc` |
| `UNSAFE_CODE` | `unsafeCode` (additive rule) | `["unsafe"]` | `emphasis` / subtle warning tint |
| `CFG_DISABLED_CODE` | `cfgDisabled` (additive rule) | `["inactive"]` | `comment` (faded) |
| `GENERATED_ITEM` | `generatedItem` (additive rule) | `["macro"]` | `function` |

---

## 3. GPUI UI Design (`crates/rover_ui`)

### 3.1 Crate Layout & Minimal Upstream Zed Touchpoints

All Rover GPUI views live in a single workspace crate **`crates/rover_ui`**:

```text
crates/rover_ui/
├── Cargo.toml                  # [lib] path = "src/rover_ui.rs"
└── src/
    ├── rover_ui.rs             # pub fn init(cx: &mut App) + workspace subscriptions
    ├── protocol.rs             # Typed serde structs mirroring §2.3 rover/* LSP methods
    ├── protocol/               # cargo, console, editing, generate, notifications, refactoring, ssr
    ├── client.rs               # RoverClient helper wrapping LspStore::{request_custom, notify_custom}
    ├── actions.rs              # actions!(rover, [...]) for all commands, panels & refactorings
    ├── modal_utils.rs          # Shared modal building blocks (cancel, footer, inputs, debounced validation)
    ├── cargo_panel.rs          # §3.2 Cargo Workspace & Features Panel
    ├── cargo_panel/            # model.rs (tree state), render.rs (GPUI view)
    ├── linter_status.rs        # §3.3 External Linter Status Bar Widget & Slow-Run Popover
    ├── banners.rs              # §3.4 Editor Notification Banners (No Cargo / Toolchain / Stdlib)
    ├── macro_expansion.rs      # §3.5 Macro Expansion Preview & Single-Step Modal
    ├── new_crate_modal.rs      # §3.6 New Cargo Crate Modal
    ├── new_project_modal.rs    # §3.7 New Rust Project & Add User Template Modals
    ├── repl_panel.rs           # §3.8 Evcxr Rust REPL Console Panel
    ├── repl_panel/             # state.rs (session/history), completion.rs, render.rs
    ├── ssr_modal.rs            # §3.16 Structural Search & Replace Modal
    ├── editor_actions.rs       # §3.17 Quick Editor Surfaces (Surround With, Expr Type, Features, Playground...)
    ├── refactoring.rs          # Dispatch table mapping RefactoringKind -> GPUI modal / chooser
    └── refactoring/
        ├── change_signature_modal.rs   # §3.9
        ├── extract_function_modal.rs   # §3.10
        ├── inline_modal.rs             # §3.11
        ├── move_items_modal.rs         # §3.12
        ├── move_files_modal.rs         # §3.13
        ├── extract_member_modals.rs    # §3.14 (Extract Trait & Extract Struct Fields)
        ├── member_chooser_modal.rs     # §3.15 (Generate Constructor/Getter/Setter & Implement Members)
        ├── choosers.rs                 # §3.15 (Expression/Occurrences/Scope/Function popovers & linked rename)
        └── suggested_refactoring.rs    # §3.16 (Suggested Refactoring gutter/action pill & dialog)
```

**Minimal Upstream Zed Edits (Rebase Budget)**:
- `crates/proto/{proto/lsp.proto,proto/zed.proto,src/proto.rs}` + `crates/collab/src/rpc.rs`: Generic `LspExtCustomRequest`/`Response` + `UpdateLanguageServer::CustomNotification`.
- `crates/lsp/src/lsp.rs`: `request_raw`, `notify_raw`, `on_raw_notification`.
- `crates/project/src/lsp_store.rs`, `rust_analyzer_ext.rs`, new `rover_ext.rs`: Custom proxy + generalized Rust server matching.
- `crates/language/src/{task_context.rs,language.rs}`: `lsp_task_sources()` default method + `ClientCommand::{OpenUrl, Custom}`.
- `crates/languages/src/{lib.rs,rust.rs,rover.rs}` + `crates/grammars/src/rust/semantic_token_rules.json` + `assets/settings/default.json`: Register `RoverLspAdapter`. `rover.rs` delegates the Rust presentation hooks (`process_diagnostics`, `diagnostic_message_to_markdown`, `label_for_completion`, `label_for_symbol`, `client_command`) to the unit struct `RustLspAdapter`, so `rust.rs` only gains `is_opt_in_for` and `RustContextProvider::lsp_task_sources` (~10 lines).
- `crates/editor/src/{rust_analyzer_ext.rs,runnables.rs,code_lens.rs}`: Accept `"rover"` alongside `"rust-analyzer"`, query `lsp_task_sources()`, dispatch `ClientCommand::{OpenUrl, Custom}`.
- `crates/zed/src/{main.rs,zed.rs}` + `Cargo.toml` + `crates/zed/Cargo.toml`: Call `rover_ui::init(cx)` (1 line), register `CargoPanel` & `RustReplPanel` in `initialize_panels` (2 lines), add `RoverNotificationBanner` to pane toolbar (1 line), add `RoverLinterStatusItem` to status bar (1 line).

The GPUI end-to-end tests in `rover_ui.rs` are gated behind `#[cfg(all(test, feature = "test-support"))]`; `crates/rover_ui/Cargo.toml` does not define that feature yet (adding it and its `test-support` dev-dependencies touches the root `Cargo.lock`), so they are not compiled by default.

All modals implement `workspace::ModalView`, compose `ui::Modal` / `ModalHeader` / `ModalFooter`, use `Editor::single_line` for text inputs (inheriting Zed keybindings, clipboard, selection), handle `menu::Cancel` (Esc) and `menu::Confirm` (Enter), and trap focus cleanly.

---

### 3.2 Cargo Workspace & Features Panel (`cargo_panel.rs`)

- **Replaces**: `cargo/project/toolwindow/{CargoToolWindow,CargoProjectTreeStructure,CargoProjectsTree}.kt`
- **Surface**: `workspace::Panel` docked on the right (toggle action `rover::ToggleCargoPanel`, icon `IconName::Package` / Cargo icon).
- **Toolbar**:
  - Refresh All Cargo Projects (`rover/cargo/refresh`)
  - Attach `Cargo.toml` (opens native file picker filtered to `Cargo.toml`, calls `rover/cargo/attach`)
  - Detach Selected Cargo Project (`rover/cargo/detach`, enabled when a `Project` node is selected)
  - Expand All / Collapse All tree buttons
  - Filter input (`Editor::single_line`) to filter packages/targets/features by name
- **Tree Structure** (rendered with `gpui::uniform_list` + `ui::TreeViewItem`):
  - `Project` node (`cargoProject.presentableName`): shows update status badge/tooltip (`UpToDate`, muted `NeedsUpdate`, red `UpdateFailed(reason)`).
    - `Targets` group (for root package if present) → `Target` leaves (`bin`, `lib`, `test`, `bench`, `exampleBin`, `exampleLib`, `customBuild`) with distinct target kind icon and tooltip (`"<Kind> target <name>"`).
    - `Features` group (for root package if non-empty) → `Feature` leaves rendered with `ui::Checkbox` (`ToggleState::Selected` / `Unselected`) + feature name + muted implied-feature summary. Clicking toggles via `rover/cargo/modifyFeatures`.
    - `WorkspaceMember` nodes (sorted alphabetically) → each expands into `Targets` and `Features`.
- **Behaviour**:
  - Double-clicking (or pressing Enter on) any runnable `Target` calls `rover/cargo/runTarget` and schedules the resulting `TaskTemplate` in Zed's `TaskStore` (`run` for `Bin`/`ExampleBin`, `build` for `Lib`/`ExampleLib`, `test` for `Test`, `bench` for `Bench`).
  - Right-click context menu on `Project`: Refresh, Open `Cargo.toml`, Detach; on `Target`: Run/Test/Build, Open crate root; on `Features` header: Enable All Features, Disable All Features.
  - Subscribes to `rover/cargoProjectsChanged` to refresh automatically; displays `"There are no Cargo projects to display."` empty state with an "Attach Cargo.toml" CTA when empty.

---

### 3.3 External Linter Status Bar Widget & Slow-Run Popover (`linter_status.rs`)

- **Replaces**: `ide/status/RsExternalLinterWidget.kt`, `ide/notifications/RsExternalLinterSlowRunNotifier.kt`
- **Surface**: `workspace::StatusItemView` placed on the left side of Zed's status bar (visible whenever the workspace has an active `rover` server / Cargo project).
- **Display**:
  - Label: `"Cargo Check"` or `"Clippy"` (from `rover/linterStatus.tool`).
  - Icon: spinning gear (`inProgress`), solid gear (`runOnTheFly == true`), muted/crossed gear (`runOnTheFly == false`).
  - Tooltip: `"<Tool> is in progress"` or `"<Tool> on-the-fly analysis is turned on/off"`.
- **Click Interaction (`ui::PopoverMenu` / `ContextMenu`)**:
  - Toggle "Run External Linter on the Fly" (`rover/linter/configure { runOnTheFly }`)
  - Switch tool: "Use Cargo Check" / "Use Clippy" (`rover/linter/configure { tool }`)
  - "Run External Linter Now" (`rust-analyzer/runFlycheck`)
  - "Cancel Running Linter" (`rust-analyzer/cancelFlycheck`, shown when `inProgress`)
  - "Clear Linter Diagnostics" (`rust-analyzer/clearFlycheck`)
  - "Open Rover Settings" (opens `settings.json` focused on `lsp.rover`)
- **Slow-Run Notification**:
  - `rover-lsp` tracks the sliding window of the last 5 linter runs; when all 5 exceed the configured threshold (`externalLinter.maxDurationMs`), it sets `slowRunWarning: true` in `rover/linterStatus`.
  - Unless dismissed in `db::kvp` (`rover.external_linter.slow_run.dismissed`), `RoverLinterStatusItem` displays a `Severity::Warning` workspace toast / popover: *"Low performance due to Rust external linter"* with two actions: **"Disable"** (`rover/linter/configure { runOnTheFly: false }`) and **"Don't show again"** (persists dismissal key).

---

### 3.4 Editor Notification Banners (`banners.rs`)

- **Replaces**: `ide/notifications/NoCargoProjectNotificationProvider.kt`, `ide/notifications/MissingToolchainNotificationProvider.kt`
- **Surface**: `workspace::ToolbarItemView` attached to pane toolbars (modeled directly on `crates/language_onboarding/src/python.rs::BasedPyrightBanner`), rendering `ui::Banner` (`Severity::Warning`) at `ToolbarItemLocation::Secondary` ONLY when the active pane item is a Rust (`.rs`) or `Cargo.toml` editor and the corresponding banner applies and is not dismissed.
- **Banner Variants** (driven by `rover/bannerState` notification):
  1. **`noCargoProjects`**: *"No Cargo projects found."*
     - Actions: **"Attach Cargo.toml"** (file picker → `rover/cargo/attach`), **"Don't show again"** (persisted per-project in `db::kvp`).
  2. **`fileNotInCargoProject`**: *"This file does not belong to any Cargo project."*
     - Actions: **"Attach Cargo.toml"** (if active buffer is `Cargo.toml`, attaches it directly via `rover/cargo/attach`; otherwise opens file picker), **"Don't show again"** (persisted per file URI).
  3. **`noRustToolchain`**: *"No Rust toolchain configured."*
     - Actions: **"Configure Toolchain"** (opens `settings.json` or toolchain path input → `rover/toolchain/configure`), **"Don't show again"**.
  4. **`noAttachedStdlib`**: *"Cannot attach standard library sources."* (shown only when `rustup` is unavailable and stdlib could not be auto-discovered)
     - Actions: **"Attach Manually"** (directory picker → `rover/toolchain/configure { explicitPathToStdlib }`; shows error toast if server returns `valid: false`), **"Don't show again"**.

---

### 3.5 Macro Expansion View & Actions (`macro_expansion.rs`)

- **Replaces**: `ide/actions/macroExpansion/{RsShowMacroExpansionGroup,RsShowMacroExpansionActions,MacroExpansionViewUtils}.kt`
- **Actions**:
  - `rover::ShowRecursiveMacroExpansion` (also aliased/compatible with Zed's `editor::ExpandMacroRecursively`)
  - `rover::ShowSingleStepMacroExpansion`
- **Surface**:
  - **Quick Preview Modal (`MacroExpansionModal`)**: Opens via `workspace.toggle_modal(...)` showing:
    - `ModalHeader` with title from server (`"First level expansion of foo!"`, `"Recursive expansion of #[derive(Debug)]"`, etc.).
    - Body: Read-only syntax-highlighted Rust `Editor` (line numbers/folding disabled, clean monospace code preview) populated with `expansion`.
    - `ModalFooter` actions:
      - **"Expand Next Step"** (visible when `!recursive && canExpandFurther`; calls `rover/expandMacro` with `step + 1` and updates buffer in-place)
      - **"Expand Recursively"** (visible when `!recursive`; calls `rover/expandMacro { recursive: true }`)
      - **"Open in Tab"** (opens read-only `MultiBuffer::singleton` editor tab in active pane)
      - **"Copy"** (writes expansion to clipboard)
      - **"Close"** (`Esc`)
  - **Error handling**: If `rover/expandMacro` returns `error != null`, displays an error notification toast with the formatted `GetMacroExpansionError` message instead of opening an empty modal.

---

### 3.6 New Cargo Crate Modal (`new_crate_modal.rs`)

- **Replaces**: `ide/actions/ui/CargoNewCrateDialog.kt`
- **Action**: `rover::NewCargoCrate` (also invocable from Project Panel / Cargo Panel context menus on any directory).
- **Fields**:
  - **Parent Directory**: Read-only path label (defaults to selected directory or workspace root).
  - **Name**: `Editor::single_line` (auto-focused on open).
  - **Type**: `ui::DropdownMenu` with options `"Binary"` (`binary: true`, default) and `"Library"` (`binary: false`).
- **Validation**:
  - Debounced call (100 ms) to `rover/createCrate { validateOnly: true, ... }` on every name/type change (running `RsPackageNameValidator.validate(name, binary)` + duplicate directory existence check on the server/remote host).
  - Displays inline `Color::Error` validation message beneath the Name field and disables **"Create"** button when invalid or empty.
- **Apply**: Calls `rover/createCrate { validateOnly: false, ... }`, triggers `rover/cargo/refresh`, and opens the newly created `Cargo.toml` or `src/{main,lib}.rs`.

---

### 3.7 New Rust Project & Add User Template Modals (`new_project_modal.rs`)

- **Replaces**: `ide/newProject/ui/{RsNewProjectPanel,AddUserTemplateDialog}.kt`
- **Action**: `rover::NewRustProject`
- **Fields (`NewRustProjectModal`)**:
  - **Location**: `Editor::single_line` + Browse directory button.
  - **Project Name**: `Editor::single_line` (auto-focused).
  - **Toolchain Location**: `Editor::single_line` (pre-filled with `detectedToolchain` from `rover/newProject/templates`).
  - **Project Template List**: Scrollable list populated from `rover/newProject/templates` plus user templates persisted in Zed's `db::kvp` (`rover.user_project_templates`):
    - Defaults: `Binary (application)`, `Library`, `Procedural Macro`, `WebAssembly Lib`.
    - Each custom template row displays `name` + muted `shortLink` (host/repo).
    - List toolbar at bottom: **`+` Add Template** (opens `AddUserTemplateModal`) and **`-` Remove Template** (disabled for built-in default templates).
  - **Conditional `cargo-generate` Banner**: When a custom template is selected and `needInstallCargoGenerate == true`, displays an inline warning banner with **"Install cargo-generate using cargo"** button (`rover/newProject/installCargoGenerate`, showing progress spinner and error toast on non-zero exit).
- **Nested Modal (`AddUserTemplateModal`)**:
  - **Repository URL**: `Editor::single_line` (auto-focused) with helper caption (`"Git repository URL, e.g. https://github.com/user/template"`). When a full `http://` or `https://` URL is pasted and Name is empty, automatically suggests `name = url.trim_end_matches('/').trim_end_matches(".git").rsplit('/').next()`.
  - **Template Name**: `Editor::single_line`.
  - **Validation**: Name must be non-blank and unique across existing user templates; URL must be non-blank.
  - **Apply**: Appends to `db::kvp`, closes nested modal, refreshes parent list.
- **Validation & Apply (`NewRustProjectModal`)**:
  - Calls `rover/newProject/validate`; disables **"Create"** if `needInstallCargoGenerate` or invalid name/location/toolchain.
  - On **"Create"**: Calls `rover/newProject/create` and opens the created project folder in Zed via `workspace.open_paths`.

---

### 3.8 Evcxr Rust REPL Console Panel (`repl_panel.rs`)

- **Replaces**: `ide/console/{RsConsoleRunner,RsConsoleView,RsConsoleCommunication,RsConsoleVariablesView}.kt`
- **Action**: `rover::ToggleRustReplPanel`, `rover::StartRustRepl`
- **Surface**: `workspace::Panel` docked at the bottom (`DockPosition::Bottom`), split horizontally (2:1 ratio when Variables pane is toggled on):
  - **Left/Main Console Area**:
    - **Toolbar**: Execute (`Ctrl+Enter`), Restart (`rover/console/restart`), Stop (`rover/console/stop`), Clear (`:clear` command), Soft Wrap toggle, Scroll to End toggle, Command History picker, Show/Hide Variables toggle.
    - **Output Log**: Scrollable read-only styled text view showing echoed commands (`>> ` / `.. `), `stdout`, `stderr` (red), and `system` messages streamed from `rover/consoleOutput` notifications. (Replaces `\u0091`/`\u0092` execution markers cleanly inside `rover-lsp` before emitting `executionFinished: { success }`.)
    - **Input Editor**: Multiline Rust-highlighted `Editor` with `>> ` prompt, placeholder `"Ctrl+Enter to execute"`, Up/Down history navigation, and completion powered by `rover/console/complete` against the accumulated `RsConsoleCodeFragmentContext`.
  - **Right Variables Pane** (collapsible, persisted toggle):
    - Tree view populated by `rover/console/variables` after every successful execution (`executionFinished.success == true`), displaying declared variables, functions, types, and types/signatures (mirroring `RsConsoleVariablesView`). Empty state: `"No variables yet"`.
- **Missing `evcxr` handling**: If `rover/console/start` reports `evcxrInstalled: false`, renders an inline banner with a **"Install evcxr_repl"** button spawning a Zed task (`cargo install evcxr_repl`).

---

### 3.9 Change Signature Modal (`refactoring/change_signature_modal.rs`)

- **Replaces**: `ide/refactoring/changeSignature/RsChangeSignatureDialog.kt`
- **Action**: `rover::ChangeSignature` (also triggered from Code Actions via `rover.triggerRefactoring`).
- **Prepared Data**: `rover/refactoring/prepare { kind: "changeSignature" }`.
- **Fields & Layout**:
  - **Top Row (3 equal-width columns when `allowsVisibilityChange`, 2 otherwise)**:
    1. **Visibility** (conditional on `allowsVisibilityChange`): Editable dropdown/combobox (`Editor::single_line` + preset menu `""`, `"pub"`, `"pub(crate)"`, `"pub(super)"`, plus arbitrary `pub(in ...)` strings).
    2. **Name**: `Editor::single_line` (auto-focused).
    3. **Return Type**: `Editor::single_line` (empty string maps to `()`).
  - **Parameters Section**:
    - Editable table with columns: **Pattern** (`Editor::single_line`), **Type** (`Editor::single_line`), **Default Value** (`Editor::single_line`, enabled for newly added parameters `oldIndex == null` or all parameters for call-site insertion).
    - Row toolbar: **Add (`+`)** (creates `p<N>` with empty type), **Remove (`-`)**, **Move Up (`↑`)**, **Move Down (`↓`)**.
  - **Modifiers Row**:
    - `ui::Checkbox` **"async"** (`isAsync`)
    - `ui::Checkbox` **"unsafe"** (`isUnsafe`)
  - **Signature Preview**:
    - Read-only syntax-highlighted Rust `Editor` showing the live signature returned by `rover/refactoring/validate`.
  - **Validation Error Banner**: Inline red label when `valid == false`.
- **Validation Rules** (enforced via debounced `rover/refactoring/validate`):
  - Function name must be a valid Rust identifier (`isValidRustVariableIdentifier`).
  - Return type must be blank (`()`) or parse as a valid `RsTypeReference`.
  - Visibility (if shown) must be blank or parse as a valid `RsVis`.
  - Every parameter must have a valid pattern, non-empty valid `RsTypeReference`, and (if non-empty) valid `RsExpr` default value.
  - **"Refactor"** button is disabled whenever `valid == false`.
- **Apply**: Calls `rover/refactoring/apply` (applies edits via `workspace/applyEdit`); if `status == "conflicts"`, opens a conflict confirmation dialog before retrying with `forceIgnoreConflicts: true`.

---

### 3.10 Extract Function Modal (`refactoring/extract_function_modal.rs`)

- **Replaces**: `ide/refactoring/extractFunction/{ExtractFunctionParameterTablePanel,ui}.kt`
- **Action**: `rover::ExtractFunction`
- **Prepared Data**: `rover/refactoring/prepare { kind: "extractFunction" }`.
- **Fields & Layout**:
  - **Name**: `Editor::single_line` (auto-focused; pre-filled with `suggestedName`, if any).
  - **Visibility**: `ui::DropdownMenu` with `"Private"` (default) and `"Public"`.
  - **Parameters Table** (4 columns mirroring `ExtractFunctionParameterTablePanel`):
    1. **Selected** (fixed narrow column): `ui::Checkbox` (`parameter.selected`).
    2. **Name**: Editable `Editor::single_line` (validated via `isValidRustVariableIdentifier`).
    3. **Type**: Read-only monospace label (`parameter.ty` or `"_"`).
    4. **Mutable**: `ui::Checkbox` (`parameter.isMutable`).
  - **Signature Preview**: Read-only syntax-highlighted Rust `Editor` updated live via `rover/refactoring/validate`.
- **Validation**:
  - **"Extract"** (`OK`) button starts disabled if `name` is empty and is enabled only when `rover/refactoring/validate` returns `valid: true` (valid Rust identifier for function name and all selected parameter names).
- **Apply**: Calls `rover/refactoring/apply`.

---

### 3.11 Inline Function / Type Alias / Value Modal (`refactoring/inline_modal.rs`)

- **Replaces**: `ide/refactoring/{inlineFunction/RsInlineFunctionDialog,inlineTypeAlias/RsInlineTypeAliasDialog,inlineValue/RsInlineValueDialog}.kt`
- **Action**: `rover::Inline`
- **Prepared Data**: `rover/refactoring/prepare { kind: "inline" }`.
- **Dynamic Title & Header**:
  - Title: `"Inline Function"`, `"Inline Method"`, `"Inline Type Alias"`, `"Inline Variable"`, or `"Inline Constant"`.
  - Description label: `"<Kind> '<name>' (<occurrencesCount> occurrences)"` (omitting count if `< 0` / unknown).
- **Radio Options** (rendered with radio indicator buttons; up to 3 mutually exclusive choices matching `RsInlineDialog`):
  1. **`inlineAllAndRemove`**:
     - Label: `"Inline all and remove the <method/type alias/local>"` (or `"Inline all invocations in project"` if `!isWritable`).
     - Enabled unless `allowInlineThisOnly`.
  2. **`inlineAllAndKeep`**:
     - Label: `"Inline all and keep the <method/variable/constant>"`.
     - Shown only when `allowKeepDeclaration && isWritable && !allowInlineThisOnly`.
  3. **`inlineThisOnly`**:
     - Label: `"Inline this only and keep the <method/type alias/variable/constant>"`.
     - Shown when `invokedOnReference`; forced selected and only option when `allowInlineThisOnly`.
- **Apply**: Calls `rover/refactoring/apply { mode }` (applying edits via `workspace/applyEdit`, showing conflict confirmation if needed).

---

### 3.12 Move Top-Level Items Modal & Grouped Member Tree (`refactoring/move_items_modal.rs`)

- **Replaces**: `ide/refactoring/move/{RsMoveTopLevelItemsDialog,RsMoveMemberSelection}.kt`
- **Action**: `rover::MoveItems`
- **Prepared Data**: `rover/refactoring/prepare { kind: "moveItems" }`.
- **Fields & Layout**:
  - **From**: Read-only `Editor::single_line` showing `sourceFilePath`.
  - **To**: Editable `Editor::single_line` + Browse button, initialized to `suggestedTargetPath` (same as `sourceFilePath` with filename stem selected so the user can immediately type a sibling module name; non-existent `.rs` paths will be created and attached to the module tree by `rover-lsp`).
  - **Items to Move (Hierarchical Checkbox Tree)**:
    - Mirrors `RsMoveMemberSelectionTree` + `RsMoveItemAndImplsInfo`:
      - Top-level structs, enums, traits, and type aliases that have associated `impl` blocks in the same module are grouped under a collapsible parent helper node (`"struct Foo and impls"`) with a **tri-state `ui::Checkbox`** (`Selected` / `Indeterminate` / `Unselected`). Toggling the helper node toggles all its child items (`struct Foo` + every `impl` block); toggling an individual child updates the parent's tri-state.
      - Standalone top-level items (functions, constants, modules, ungrouped impls) render as flat checkbox rows with item icon and cleaned signature text (`mod foo`, `pub fn bar(...)`, etc.).
      - Initially checked items match the cursor/selection items from `prepare`.
  - **Search for references**: `ui::Checkbox` (checked by default).
- **Validation**:
  - **"Refactor"** button enabled iff `targetPath != sourceFilePath`, `targetPath.ends_with(".rs")`, and at least 1 leaf item is checked.
  - On submit, `rover/refactoring/apply` returns `conflicts` if visibility/orphan-rule/path conflicts are detected; displays a scrollable conflicts confirmation list with **"Continue Anyway"** (`forceIgnoreConflicts: true`) and **"Cancel"**.

---

### 3.13 Move Files / Directories Modal (`refactoring/move_files_modal.rs`)

- **Replaces**: `ide/refactoring/move/RsMoveFilesOrDirectoriesDialog.kt`
- **Action**: `rover::MoveFiles` (also invocable from Project Panel context menu for `.rs` files / module directories).
- **Prepared Data**: `rover/refactoring/prepare { kind: "moveFiles", fileUris }`.
- **Fields & Layout**:
  - **Moving**: Summary label (`"Move foo.rs"` or `"Move 3 items"`).
  - **To Directory**: `Editor::single_line` + directory browse button (initialized to `initialTargetDir`).
  - **Search for references**: `ui::Checkbox` (default `true`, persisted across sessions).
- **Validation & Confirmation**:
  - Live `rover/refactoring/validate` rejects moving into the same parent directory or colliding with an existing file name in target directory.
  - If `searchForReferences == true` and target directory has no owning Rust module (`warning` returned by `validate`), prompts an inline confirmation: *"File will not be included in module tree after move. Continue?"* before applying.
- **Apply**: Calls `rover/refactoring/apply` (renames files via `workspace/applyEdit` `ResourceOp::Rename` and updates `mod` declarations & `use` paths).

---

### 3.14 Extract Trait & Extract Struct Fields Modals (`refactoring/extract_member_modals.rs`)

- **Replaces**: `ide/refactoring/{extractTrait/RsExtractTraitHandler,extractStructFields/ui,RsMemberSelectionPanel}.kt`
- **Actions**: `rover::ExtractTrait`, `rover::ExtractStructFields`.
- **`ExtractTraitModal`**:
  - **Trait Name**: `Editor::single_line` (auto-focused).
  - **Members to form trait**: Flat scrollable checkbox list (`RsMemberSelectionPanel`) displaying each member of the inherent `impl` / `trait` with icon and signature.
  - **Validation**: **"Extract"** button enabled iff `isValidRustVariableIdentifier(name)` (via `rover/refactoring/validate`) AND at least one member is checked.
- **`ExtractStructFieldsModal`**:
  - **Struct Name**: `Editor::single_line` (auto-focused).
  - **Validation**: Live `rover/refactoring/validate` checking valid Rust identifier; inline error message `"Invalid struct name"`.
- **Apply**: Calls `rover/refactoring/apply`.

---

### 3.15 Member Chooser Modal & Interactive Editor Chooser Popovers (`member_chooser_modal.rs`, `choosers.rs`)

- **Replaces**: `ide/refactoring/{generate/ui,implementMembers/ui,extraxtExpressionUi,introduceConstant/ui,introduceParameter/ui,RsInPlaceVariableIntroducer}.kt`
- **`MemberChooserModal`** (shared by `rover::GenerateConstructor`, `rover::GenerateGetter`, `rover::GenerateSetter`, `rover::ImplementMembers`):
  - Filterable checkbox list displaying parent struct/trait header + member rows (`field: Type` or `fn foo(&self) -> Bar`) with icons.
  - Pre-selects `selectedByDefault` (all fields for Generate; missing required members for Implement Members).
  - Toolbar buttons: **Select All**, **Deselect All**.
  - **"OK"** disabled if `!allowEmptySelection && selected.is_empty()`.
- **Editor Chooser Popovers (`choosers.rs`)**:
  - Used by `rover::IntroduceVariable`, `rover::IntroduceConstant`, `rover::IntroduceParameter` whenever `prepare` or `apply` returns `expressionChooser`:
    - **Target Expression Chooser**: Lists enclosing expressions (`a`, `a + b`, `foo(a + b)`).
    - **Occurrences Chooser**: `"Replace this occurrence only"` vs `"Replace all N occurrences"`.
    - **Constant Scope Chooser**: Lists enclosing insertion targets (`fn foo`, `mod bar`, `file`).
    - **Enclosing Function Chooser**: Lists enclosing functions/methods for Introduce Parameter.
  - Built on `picker::Picker` inside a compact `ModalView` popover; moving the highlight across items dynamically applies a background highlight decoration (`Editor::highlight_background`) on `candidate.highlightRange` in the active editor and clears it on dismiss!
- **In-Place Variable Rename (`RsInPlaceVariableIntroducer` parity)**:
  - When `rover/refactoring/apply` returns `nextSelection` + `linkedEditRanges`, `rover_ui` positions the editor selection on `nextSelection` and activates Zed's `LinkedEditingRanges` / multi-cursor edit across all `linkedEditRanges` so typing immediately renames the introduced binding and all its usages in-place.

---

### 3.16 Suggested Refactoring & Structural Search/Replace (`suggested_refactoring.rs`, `ssr_modal.rs`)

- **`SuggestedRefactoringPopup` (`suggested_refactoring.rs`)** — replaces `ide/refactoring/suggested/RsSuggestedRefactoringUI.kt`:
  - Subscribes to `rover/suggestedRefactoring` notifications for the active editor.
  - While active, registers a subtle inline/gutter action hint (and command `rover::ApplySuggestedRefactoring`) at `range`.
  - Triggering it opens a compact `ModalView` showing:
    - Old vs. New signature diff (`oldSignature` → `newSignature`).
    - For `kind == "changeSignature"` with newly added parameters: one `Editor::single_line` expression input per new parameter (`paramName: ty`) for the call-site default value.
    - **"Apply Refactoring"** button calls `rover/suggestedRefactoring/apply`.
- **`StructuralSearchReplaceModal` (`ssr_modal.rs`)** — replaces `ide/ssr/*` UI:
  - Action: `rover::StructuralSearchReplace`.
  - Fields:
    - **Predefined Templates** dropdown (`rover/ssr/predefined`).
    - **Search Pattern** (`Editor::multi_line`, Rust-highlighted, e.g. `$a.unwrap()`).
    - **Replace Pattern** (optional `Editor::multi_line`, e.g. `$a?`).
    - **Scope** toggle: `"Workspace"` / `"Current File"`.
    - **Search** button (`rover/ssr/search`) → displays parse error banner or scrollable match list (`file:line` + preview snippet + checkbox per match; clicking jumps editor to match).
    - **Replace Selected** / **Replace All** buttons (`rover/ssr/replace`).

---

### 3.17 Quick Editor Surfaces (`editor_actions.rs`)

Covers all remaining non-UI `intellij-rust` features that require lightweight editor UI triggers:

| Feature / Action | LSP Call | GPUI Surface |
|---|---|---|
| **Surround With** (`rover::SurroundWith`) | `rover/surroundWith/list` → `apply` | `Picker` modal listing applicable expression/statement surrounders (`if`, `while`, `for`, `loop`, `{}`, `()`, `!`, etc.) |
| **Show Expression Type** (`rover::ShowExpressionType`) | `rover/expressionType` | If 1 expression, shows compact popover with aligned `Type:` and `Coerced type:` (when adjusted); if >1 enclosing expressions, shows `Picker` with live range highlight first, then type popover |
| **Cargo.toml Feature Toggles** | Code lens `rover.toggleCargoFeature` + `rover.configureCargoFeatures` | Clicking `[✓] feat` / `[ ] feat` toggles directly; clicking `Configure features` on `[features]` opens 2-item quick-pick (`Enable all features` / `Disable all features` → `rover/cargo/modifyFeatures`) |
| **Join Lines** (`rover::JoinLines`) | `rover/joinLines` | Direct editor action (applies via `workspace/applyEdit` and updates cursor) |
| **Move Statement / Element** (`rover::MoveStatement{Up,Down,Left,Right}`) | `rover/moveStatement` | Direct editor actions preserving selection |
| **Smart Enter** (`rover::SmartEnter`) | `rover/smartEnter` | Direct editor action (completes function/struct/call/semicolon and positions cursor) |
| **Go to Super** (`rover::GoToSuper`) | `rover/gotoSuper` | Navigates directly if 1 target, or opens Zed location picker if multiple |
| **Expand / Shrink Selection** (`rover::ExpandSelection`, `rover::ShrinkSelection`) | `textDocument/selectionRange` | Maintains a per-editor selection stack and expands/shrinks along `SelectionRange.parent` |
| **Paste JSON as Rust Struct** (`rover::PasteAsRustStruct`) | `rover/pasteTransform { mode: "jsonToStruct" }` | Reads system clipboard and inserts generated `#[derive(...)] struct` at cursor |
| **Share in Rust Playground** (`rover::ShareInPlayground`) | `rover/shareInPlayground` | Confirmation modal (*"Share selected code / current file on play.rust-lang.org?"* with "Don't ask again" persisted in `db::kvp`) → background upload → notification toast with **"Copy URL"** and **"Open in Browser"** |
| **New Rust File** (`rover::NewRustFile`) | `rover/createFile` | Compact modal (File Name + `"Attach to parent module"` checkbox) |

---

## 4. Implementation History (`rover/plan/zed_tasks.json`)

The Zed integration was built as **16 tasks (`Z01`–`Z16`)** in `rover/plan/zed_tasks.json` (same schema as `rover/plan/foundation_tasks.json`), all of which landed. The graph is kept as a map of which task introduced which part of the integration.

### Dependency Graph

```text
Z01-proto-and-lsp-custom-proxy ──► Z02-project-rover-ext-and-proxy ──► Z03-languages-rover-adapter-and-settings ──► Z04-editor-rust-ext-and-runnables ──┐
                                                                                                                                                       ├──► Z06-rover-ui-crate-scaffold
Z05-rover-lsp-custom-protocol-and-handlers ────────────────────────────────────────────────────────────────────────────────────────────────────────────┘
                                                                                                                                                                   │
         ┌──────────────┬──────────────┬──────────────┬──────────────┬──────────────┬──────────────┬──────────────┬──────────────┐                                 ▼
         ▼              ▼              ▼              ▼              ▼              ▼              ▼              ▼              ▼
        Z07            Z08            Z09            Z10            Z11            Z12            Z13            Z14            Z15
     (Cargo        (Linter &      (Macro &       (New Crate/    (Evcxr         (Change Sig    (Inline &      (Extract/      (SSR
      Panel)        Banners)       Actions)       Project)       REPL)          & ExtractFn)   Move)          Choosers)      Modal)
         └──────────────┴──────────────┴──────────────┴──────────────┴──────────────┴──────────────┴──────────────┴──────────────┘
                                                                        │
                                                                        ▼
                                                       Z16-zed-wiring-keymaps-and-e2e-tests
```

- **Wave 1 (Parallel)**: `Z01` → `Z02` → `Z03` → `Z04` (Zed LSP/proto/project/languages/editor plumbing) ran in parallel with `Z05` (`rover-lsp` custom protocol handlers).
- **Wave 2**: `Z06` scaffolded `crates/rover_ui` with shared `protocol.rs`, `client.rs`, and `actions.rs`.
- **Wave 3 (9-way Parallel)**: `Z07`–`Z15` implemented every GPUI panel, modal, popover, banner, and status widget in disjoint files under `crates/rover_ui/src/`.
- **Wave 4**: `Z16` wired `rover_ui` into `crates/zed`, added default keybindings, and added local + remote GPUI `FakeLanguageServer` tests.
- **Cleanup**: `C10` replaced the `Z03` free-function extraction in `crates/languages/src/rust.rs` with direct delegation to `RustLspAdapter`; `C11` deduplicated modal helpers into `modal_utils.rs` and split `protocol.rs`, `cargo_panel.rs` and `repl_panel.rs` into submodules.
