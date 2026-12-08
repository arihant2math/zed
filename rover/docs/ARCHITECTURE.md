# Rover Architecture

Rover is a Rust code intelligence engine ported from **intellij-rust** (MIT) and the subset of the **IntelliJ Platform** (Apache-2.0) it depends on, built in pure Rust and integrated into a fork of the **Zed** editor.

This document is binding for all agents working on Rover. Every crate boundary, platform abstraction, data representation, cross-layer seam, and integration contract defined here must be followed without unilateral deviation.

---

## 1. Workspace Layout & Licensing

Rover lives inside the Zed fork as an independent Cargo workspace under `rover/`, buildable and testable with zero GPUI or Zed dependency:

```text
rover/
├── Cargo.toml                 # Standalone Cargo workspace (resolver = "2", edition = "2024")
├── LICENSE-MIT                # Ported from ~/src/intellij-rust/LICENSE
├── NOTICE-APACHE              # Derived from ~/src/intellij-community/NOTICE.txt (Apache-2.0)
├── docs/
│   ├── ARCHITECTURE.md        # This document
│   └── CONVENTIONS.md         # Mechanical Kotlin -> Rust translation rules
├── plan/                      # Machine-readable crate, mapping, foundation, and phase plans
└── crates/
    ├── rover-base/            # Core primitives, VFS, RsBundle, cancellation, colors, settings, stdext
    ├── rover-grammar-gen/     # Grammar-Kit BNF -> Rust syntax/AST/parser generator
    ├── rover-syntax/          # Lossless green/red tree, Rust & TOML lexers/parsers/AST, doc syntax
    ├── rover-cargo/           # CargoWorkspace, toolchain discovery, cargo metadata, settings, manifest_edit
    ├── rover-db/              # Incremental query DB, CachedValue, ProjectCache, StubIndex, Document edits
    ├── rover-core/            # PSI mixins, stubs, crate graph, resolve2, macros, types, MIR/DFA, import
    ├── rover-ide/             # Headless IDE features (completion, inspections, fixes, refactorings...)
    ├── rover-toml/            # Cargo.toml completion, resolution, inspections, local crates index
    ├── rover-test-harness/    # RsTestBase & marker/FileTree fixture harness
    ├── rover-tests/           # Ported test suite (5 fast-linking integration test binaries)
    └── rover-lsp/             # Standalone LSP 3.17 + rover/* server binary
```

Licensing requirements:
- `rover/LICENSE-MIT` preserves intellij-rust's MIT license notice.
- `rover/NOTICE-APACHE` preserves the Apache-2.0 notice for platform concepts derived from IntelliJ Community.
- Ported modules may include a single `//! Ported from intellij-rust: <relative-path>` header for traceability.

---

## 2. Crate Graph & Dependency Order

The 11 crates form a strict DAG (see `rover/plan/crates.json`):

```text
rover-grammar-gen (standalone codegen tool)

rover-base
  └── rover-syntax
        └── rover-cargo
              └── rover-db
                    └── rover-core
                          └── rover-ide
                                └── rover-toml
                                      ├── rover-lsp
                                      └── rover-test-harness
                                            └── rover-tests
```

### Why These Exact Crate Boundaries?

Static import analysis of `intellij-rust` (1,363 main Kotlin files) shows that inside the semantic engine (`org.rust.lang.core.*`), `psi.ext` ↔ `stubs` ↔ `crate` ↔ `resolve` ↔ `resolve2` ↔ `macros` ↔ `types` ↔ `dfa` ↔ `thir` ↔ `mir` have hundreds of mutual calls (it was a single JVM module). Splitting those into separate Cargo crates would force awkward trait-object inversions across hundreds of files and break deterministic parallel porting.

Instead, Rover cuts along the **genuinely acyclic architectural layers**:

1. **`rover-base`**: Zero language or UI dependencies. Holds `TextSize`/`TextRange`/`LineIndex`, interned IDs, `CancellationToken`, `UserDataMap`, `ModificationTracker`, `Vfs`, `RsBundle`/`RsTomlBundle`, `RsExperiments`, `IconKind`, `RsColor` (`colors`), pure code-insight settings (`RsCodeInsightSettings`, `RsProjectCodeInsightSettings`), `NotificationSink`, `Testmark`, `TaskQueue`, `Graph`, `stdext`, and non-PSI `openapiext`.
2. **`rover-grammar-gen`**: Standalone CLI/library that parses `RustParser.bnf` and emits AST/syntax-kind files (`--out-ast`) and parser code (`--out-parser`) into `rover-syntax`.
3. **`rover-syntax`**: Pure lossless green/red syntax trees, lexers, generated Rust AST (`src/generated/`) and generated Rust parser + `RustParserUtil` (`src/parser/`), literal/escape/identifier/RustDoc syntax helpers (including `RsDocElementTypes` & `RsDocCommentElementType`), `PsiPattern`, `TextEdit`, and lossless TOML syntax (`TomlFile`, `TomlTable`, etc.). Zero semantic or Cargo dependencies.
4. **`rover-cargo`**: Cargo workspace model (`CargoWorkspace`, `Package`, `Target`, `Edition`, `CfgOptions`, `FeatureGraph`, `StandardLibrary`), toolchain discovery, `cargo metadata` parsing, `Cargo`/`Rustc`/`Rustup`/`Rustfmt` tool runners, `CargoProjectsService` (production + test), project settings, and pure `Cargo.toml` manifest editing (`manifest_edit`).
5. **`rover-db`**: The incremental query database and IntelliJ platform replacement (`RoverDb`/`Project`, revision trackers, `CachedValue` memoization, `ProjectCache`, lazy AST cache with `AstLoadGuard`, `StubTree`, incremental `StubIndex`/`FileBasedIndex`, `Document`/`WorkspaceEdit`, `EventBus`, `ServiceRegistry`, `MacroExpansionOverlay`).
6. **`rover-core`**: All Rust semantic analysis (`psi` + 108 `psi::ext` mixins + `completion_utils::original_or_self`, `stubs` + 8 stub indices + `RsAliasIndex`, `crate_`, `resolve`, `resolve2`, `macros`, `types`, `dfa`, `thir`, `mir`, `doc`, `utils`). Also houses pure semantic modules that `intellij-rust` placed under `ide/` even though `lang/` depends on them: `presentation` (`Ty::render`, `RsPsiRenderer`), `import` (`ImportCandidate`, `ImportContext`, `ImportCandidatesCollector`, `UseItemWrapper`), `check_match` (match exhaustiveness), `injected` (doctest metadata), and `RsWithMacrosProjectScope`. `RsDiagnostic` is a pure data enum in `rover-core::utils::diagnostics` carrying `FixDescriptor` values; quick-fix instantiation happens in `rover-ide`.
7. **`rover-ide`**: All headless IDE features (completion + `variants_collector`, annotators, quick fixes, inspections, intentions, refactorings, formatter, typing handlers, folding, structure view, inlay hints, docs, goto navigation, find usages, line markers, highlighting, commenter, word selection, surround-with, postfix templates, SSR, TODO search, `RsDefaultValueBuilder`, and headless Cargo test/run discovery + console link filters). Zero GUI dependency.
8. **`rover-toml`**: `Cargo.toml` intelligence (completion, local crates.io index, inspections, intentions, cross-language `Cargo.toml` ↔ Rust resolution, find usages, line markers, JSON schema).
9. **`rover-test-harness`**: Complete `RsTestBase` & fixture harness depending on all engine crates.
10. **`rover-tests`**: Separate crate holding all ~700 ported test files across 5 integration test binaries (`syntax`, `cargo`, `core`, `ide`, `toml`). Keeping `rover-tests` downstream of `rover-test-harness` completely eliminates Cargo dev-dependency cycles.
11. **`rover-lsp`**: Standalone LSP 3.17 + `rover/*` server binary speaking JSON-RPC over stdio.

---

## 3. Platform Replacements

### 3.1 Lossless Green/Red Syntax Tree (`rover-syntax`)

Replaces IntelliJ's `ASTNode` / `TreeElement` / `PsiElement` tree with a custom lossless green/red tree modeled on `rowan` and `rustc`/rust-analyzer:

- **Green Tree** (`GreenNode`, `GreenToken`, `GreenElement`): Immutable, position-independent, structurally shared via `triomphe::Arc` with `SmolStr` token text and `u16` `RawSyntaxKind` (shared by both Rust `SyntaxKind` and TOML `TomlSyntaxKind`). Supports `GreenLazyNode` chameleon payloads for lazy block/macro-body parsing so stub construction never needs to retain full function bodies.
- **Red Tree** (`SyntaxNode`, `SyntaxToken`, `SyntaxElement`): Lightweight parent-linked facade over `GreenNode` caching absolute `TextRange` and carrying a pointer to `TreeRoot`. `TreeRoot` stores `TreeOrigin` (`Physical(FileId)` | `MacroExpansion { file_id, call_id }` | `CodeFragment { context_file, kind }` | `Doctest` | `Synthetic`) and a `UserDataMap`.
- **Stable Pointers** (`SyntaxNodePtr`, `AstPtr<N>`): Compact `(RawSyntaxKind, TextRange)` handles (`Copy + Send + Sync`) that safely cross query boundaries and resolve back to a `SyntaxNode` in $O(\text{depth})$.
- **Dual Stub/AST Handles (`PsiNode<N>` in `rover-core`)**: Mirrors IntelliJ's `StubBasedPsiElementBase`. A `PsiNode<N>` is either `Ast(SyntaxNode)` or `Stub { file_id: FileId, stub_id: StubId }`. Reading stub-indexed fields (name, visibility, attributes, path, type reference text, etc.) reads directly from `db.file_stub(file_id)` **without loading or parsing the full AST**. Calling `.syntax(db)` transparently loads the AST and enforces `AstLoadGuard` (so `stubOnlyResolve` and `stubOnlyTypeInfer` tests fail immediately if code accidentally forces an AST load on another file).
- **BNF Parser Generator (`rover-grammar-gen`)**: Parses `~/src/intellij-rust/src/main/grammars/RustParser.bnf` directly and emits two cleanly separated targets so AST generation and parser wiring have no circular compile dependency:
  - `--out-ast rover/crates/rover-syntax/src/generated/`:
    - `syntax_kind.rs` (`SyntaxKind` enum for all tokens, doc tokens, and composite nodes)
    - `nodes.rs` (typed AST wrapper structs, `extends` sum enums like `RsExpr`/`RsPat`/`RsTypeReference`, `implements` marker traits, and all Grammar-Kit child/token accessors)
    - `stub_kinds.rs` (const metadata table for all stubbed rules)
  - `--out-parser rover/crates/rover-syntax/src/parser/generated_parser.rs`:
    - Recursive-descent + Pratt expression parser operating on `PsiBuilder`, faithfully preserving `pin`, `recoverWhile`, `left`/`inner`/`upper`, `meta`, edge token binders, `external` hooks into `crate::parser::rust_parser_util::*`, and all `extraRoot` code fragment entry points.

Generated files are checked into `rover/crates/rover-syntax/src/` and verified with `cargo run -p rover-grammar-gen -- --check ...`.

### 3.2 Incremental Query Database (`rover-db`) — Decision: Custom `RoverDb` over `salsa`

**Decision**: Implement a purpose-built incremental query database (`RoverDb`, ~1,200 LOC in `rover-db`) modeled on IntelliJ's modification trackers + `CachedValuesManager` and rust-analyzer's snapshot/cancellation model, rather than using the external `salsa` crate.

**Justification**:
1. **Semantic fit with `intellij-rust`**: `intellij-rust`'s incrementality is designed around:
   - Coarse-grained monotonic modification trackers (`rustStructureModificationTracker`, `rustStructureModificationTrackerInDependencies`, `psiModificationTracker`, `cargoProjectsModificationTracker`) that intentionally **do not** invalidate global caches when edits happen inside function bodies.
   - Stateful incremental patching in `DefMapService` (which tracks per-crate `changedFiles` and updates `CrateDefMap` incrementally in-place rather than recomputing pure functional trees from scratch).
   - `CachedValuesManager.getCachedValue(psiElement, deps)` memoization with `RecursionManager.doPreventingRecursion` cycle breaking.
   - Out-of-process stateful proc-macro expansion (`ProcMacroServerPool`) and virtual file overlay (`MacroExpansionFileSystem`).
2. **Avoids `salsa` impedance mismatch**: `salsa` requires strictly pure, side-effect-free queries with `Clone + Eq + Hash` inputs/outputs and strict single-framework ownership, which would force rewriting `DefMapService`, `MacroExpansionManager`, `RsInferenceContext`, and `StubIndex` instead of faithfully porting their proven semantics.
3. **Performance & memory control**: `RoverDb` uses `DashMap` with stamp validation (`Deps` bitmask + per-file `Revision`), bounded LRU/soft eviction for expression-level caches (e.g., `RsInferenceResult`), and zero-copy `Arc` sharing across snapshots.

#### Core `RoverDb` Mechanics

- **Revisions (`DbRevisions`)**:
  - `global_rev: AtomicU64` — bumped on every write transaction.
  - `rust_structure_rev: AtomicU64` — bumped on Rust PSI changes outside function bodies (matches `RsPsiManager.rustStructureModificationTracker`).
  - `deps_structure_rev: AtomicU64` — bumped only when non-workspace dependency/stdlib files change.
  - `psi_rev: AtomicU64` — bumped on any file content change.
  - `cargo_rev: AtomicU64` — bumped on Cargo project/workspace/cfg/feature changes.
  - Per-`FileId` `(content_rev, structure_rev)` stamps.
- **Caching (`db.cached(key, deps, compute)`) & `ProjectCache`**:
  - Keys are typed `(CacheNamespace, FileId/StubId/NodePtr, extra)`.
  - Each entry stores `(value: Arc<V>, recorded_stamps: DepStamps)`.
  - On hit with matching stamps, returns `Arc::clone(&value)` lock-free via `DashMap`.
  - Protected by thread-local `recursion_guard` (replaces `RecursionManager.doPreventingRecursion`) returning `None` on re-entrant cycles.
- **Service Registry (`db.service::<T>()`)**:
  - Typed `Arc<dyn Any + Send + Sync>` slots registered during `RoverDb` initialization (`CargoProjectsService`, `RsPsiManager`, `CrateGraphService`, `DefMapService`, `MacroExpansionManager`, `ProcMacroApplicationService`).
  - Allows ported code to call `db.crate_graph()`, `db.def_map_service()`, `db.macro_expansion_manager()`, `db.cargo_projects()` identically to IntelliJ's `project.<service>` extension properties.
- **Event Bus (`EventBus`)**:
  - Synchronous typed broadcast channels emitted inside write transactions (`CargoProjectsChanged`, `RustStructureChanged`, `RustPsiChanged`, `SettingsChanged`), replacing IntelliJ's `MessageBus`.

### 3.3 Stubs & Incremental Indices (`rover-db` + `rover-core`)

Replaces IntelliJ's `StubTree`, `StubIndex`, and `FileBasedIndex`:

- Every indexed Rust file computes a compact `StubTree` (`Vec<StubNodeData>` indexed by `StubId`) containing only declaration-level structure (items, mods, uses, impls, macros, attributes, paths, type references — skipping function bodies unless `BlockMayHaveStubsHeuristic` detects local items/macros).
- `rover-db` maintains incremental per-file inverted indices:
  - **Forward map**: `FileId -> Vec<(IndexId, IndexKey, IndexValue)>`
  - **Inverted map**: `(IndexId, IndexKey) -> DashMap<FileId, SmallVec<[IndexValue; 2]>>`
- On file edit, `rover-db` removes only that `FileId`'s prior entries from the inverted maps and inserts its newly indexed entries. Queries filter by `GlobalSearchScope` (`AllScope`, `ProjectScope`, `WithMacrosScope`, `FileSetScope`).
- All 8 IntelliJ-Rust stub indices + 1 file-based index are preserved 1-to-1:
  1. `RsModulesIndex` (mod decl target filename → `RsModDeclItem`)
  2. `RsNamedElementIndex` (short name → `RsNamedElement`)
  3. `RsGotoClassIndex` (type/trait/enum/struct name → `RsNamedElement`)
  4. `RsFeatureIndex` (`#[feature(...)]` attributes)
  5. `RsCfgNotTestIndex` (files/items with `#[cfg(not(test))]`)
  6. `RsImplIndex` (`TyFingerprint` → `RsImplItem`, both inherent and trait impls)
  7. `RsLangItemIndex` (`#[lang = "..."]` → `RsItemElement`)
  8. `RsMacroIndex` (macro name → `RsMacro` / `RsMacro2`)
  9. `RsAliasIndex` (file-based index: `use a as b` / `type Alias = Target` alias map)

### 3.4 Virtual File System (`rover-base::vfs`)

Replaces IntelliJ `VirtualFile` / `LocalFileSystem` / `LightVirtualFile`:

- Unified `Vfs` mapping normalized `VfsPath` (`Local(Utf8PathBuf)` | `Memory(String)` | `Macro(String)`) to a dense `FileId(u32)`.
- Supports three layers with overlay precedence:
  1. **Unsaved editor / LSP buffer overlay** (modified in-memory text for open documents)
  2. **Virtual macro expansion overlay** (`MacroExpansionOverlay` in `rover-db`, `macro://...` paths)
  3. **Local disk filesystem** (lazy read + mtime/content-hash tracking)
- In unit tests, the entire project lives in the `Memory` layer (zero disk I/O unless a test explicitly exercises real `cargo`/`rustc`).

### 3.5 Project Model (`rover-cargo` + `rover-core::crate_`)

Faithfully preserves IntelliJ-Rust's two-layer model:

1. **Cargo Layer (`rover-cargo`)**: `CargoProjectsService` → `CargoProject` → `CargoWorkspace` → `Package` → `Target` (with `Edition`, `CfgOptions`, `FeatureGraph`, `StandardLibrary`). Acquired via `cargo metadata` (or `TestCargoProjectsServiceImpl` in tests).
2. **Crate Graph Layer (`rover-core::crate_`)**: `CrateGraphService` transforms `CargoWorkspace` targets into a topologically sorted DAG of `Crate`s (`CratePersistentId`, root `FileId`, `Edition`, `CfgOptions`, dependencies with cyclic dev-dependencies pruned, plus `FakeCrate` / `DoctestCrate` / `FakeDetachedCrate` for detached files and doctests).

### 3.6 Macro Expansion Storage & Proc-Macro Expander (`rover-core::macros`)

- **Declarative (`macro_rules!`) & Builtin Macros**: Expanded purely in-process (`macros::decl`, `macros::builtin`).
- **Procedural Macros (derive, attribute, function-like)**: Expanded out-of-process via `ProcMacroServerPool` (`macros::proc_client`), maintaining a bounded pool (default 4) of `rust-analyzer-proc-macro-srv` / `rustc` `proc-macro-srv` child processes speaking the exact `FlatTree` JSON-lines protocol (matching `intellij-rust`'s `ProcMacroServerPool.kt`). Includes API version negotiation, per-request timeout, and automatic respawn on crash.
- **Storage**: Expanded output text and its bidirectional `RangeMap` are stored in `MacroExpansionOverlay` (virtual `FileId`s in `Vfs`, indexed into `StubIndex` automatically so items/impls/modules generated by macros are discoverable via `RsImplIndex`, `RsNamedElementIndex`, and `resolve2`). No temp files are written to disk during normal execution; optional disk cache may be added in the performance phase.

### 3.7 Concurrency, Threading, and Cancellation

Replaces IntelliJ's `ReadAction` / `WriteAction` / `ProgressManager.checkCanceled()`:

- **Single-writer, multi-reader epoch model**:
  - `RoverDb` guards structural mutations with a `parking_lot::RwLock<()>` epoch lock plus an active `CancellationSource`.
  - Background read queries acquire a `DbSnapshot` (shared read lock + clone of current `CancellationToken`) and run concurrently on a bounded `rayon` worker pool.
  - Any mutation (`apply_change`, e.g., LSP `didChange` or `WorkspaceEdit`) immediately triggers `cancel_source.cancel()`, waits for active readers to unwind at their next `check_canceled()` point, applies the change, bumps revisions, installs a fresh `CancellationSource`, and releases the lock.
- **Cooperative cancellation**: Long loops (name resolution, `DefMap` building, type inference, completion, inspections, find usages) call `rover_base::cancel::check_canceled_current()`. When cancelled, it unwinds via `std::panic::resume_unwind(Box::new(Cancelled))` (caught cleanly at the query/LSP handler boundary via `catch_unwind` and translated to LSP error `-32800 RequestCancelled` or `Err(Cancelled)`).

### 3.8 Document Mutations (`rover-db::edit`)

IntelliJ-Rust mutates PSI trees in place inside `WriteCommandAction` (`element.replace(...)`, `element.addAfter(...)`, `element.delete()`). Because Rover's syntax tree is immutable green/red, mutable PSI operations are modeled via `PsiEditor` / `TextEditBuilder`:
- Intention actions, quick fixes, and refactorings record edits (`replace(range, text)`, `insert(offset, text)`, `delete(range)`) against a `PsiTransaction` / `WorkspaceEdit` (using `RsPsiFactory` to format/validate replacement snippets).
- When a multi-step refactoring needs an updated AST mid-flight (e.g., rename + add import), `PsiTransaction::commit_to_db(db)` applies the `TextEdit` batch to `Vfs`, re-parses affected files incrementally, and continues cleanly.
- At the LSP boundary, the accumulated `WorkspaceEdit` is returned directly to Zed.

### 3.9 Cross-Layer Decoupling Seams (Binding for Skeleton & Body Agents)

In `intellij-rust`, a single JVM module allowed a small number of upward calls from lower layers into higher layers. Rover eliminates every single upward dependency via these exact seams:

1. **`RsDiagnostic`, `CompilerFeature`, `TypeInferenceWalker` (`rover-core` → `rover-ide`)**:
   - `rover-core::utils::rs_diagnostic` defines `RsDiagnostic` and `FixDescriptor` as pure data (no `LocalQuickFix`, no `RsAnnotationHolder`, no `RsProblemsHolder`).
   - `rover-core::lang_core::compiler_feature` emits `RsDiagnostic` values directly; `rover-ide::annotator::diagnostic_fixes` attaches concrete `LocalQuickFix` instances (`AddFeatureAttributeFix`, `RemoveStructLiteralFieldFix`, `ImplementMembersFix`, etc.) when converting `RsDiagnostic` to `Annotation` / `ProblemDescriptor`.
2. **`Processors.kt` (`rover-core::resolve::processors` ↔ `rover-ide::completion`)**:
   - All resolve processors, `filter_completion_variants_by_visibility`, and `should_hide_element_in_completion` live in `rover-core::resolve::processors`.
   - `collect_completion_variants` and `CompletionVariantsCollector` (which build `LookupElement`s into `CompletionResultSet`) live in `rover-ide::completion::variants_collector`.
3. **Format-string parsing (`BuiltinMacroExpander` ↔ `RsFormatMacroAnnotator`)**:
   - The pure `parse_format_parameters` function (split out of `ide/annotator/format/impl.kt`) lives in `rover-core::macros::builtin::format_parser` and is shared by both `BuiltinMacroExpander` (`rover-core`) and `RsFormatMacroAnnotator` (`rover-ide`).
4. **Cargo ↔ Core/DB notifications (`rover-cargo` ↔ `rover-db`/`rover-core`)**:
   - `CargoProjectsService` / `CargoProjectImpl` / `TestCargoProjectsServiceImpl` / `CargoSettingsFilesService` never import `RsPsiManager`, `MacroExpansionManager`, or `ProcMacroServerPool`. Instead, they invoke registered `CargoEventListener` callbacks (wired by `RoverDb::events()` to bump `cargo_rev`/`rust_structure_rev` and trigger macro/proc-macro refresh).
   - `Rustfmt` takes `(edition: Edition, path: &VfsPath, text: &str)` instead of `RsFile`.
   - `RustcSpan::is_valid(&self) -> bool` lives directly on `RustcSpan` in `rover-cargo::toolchain::impl_::rustc_message`.
5. **Syntax ↔ Stubs (`rover-syntax` ↔ `rover-core::stubs`)**:
   - `rover-syntax` owns pure `SyntaxKind` tokens and composite kinds (including `DOC_*` tokens in `rover-syntax::doc_syntax`) with zero references to `RsFileStub` / `RsPathStub`. `rover-core::stubs` attaches stub builders and indexers by dispatching on `SyntaxKind`.
6. **IDE ↔ TOML (`rover-ide` ↔ `rover-toml`)**:
   - `add_cargo_dependency`, `find_dependency_features`, and `toml_file` live in `rover-cargo::manifest_edit` (operating on `rover_syntax::toml_syntax::TomlFile`), so `AddTokioMainFix` (`rover-ide`) never imports `rover-toml`.
   - `RustStringLiteralInsertionHandler` lives in `rover-ide::completion::utils`, shared by `RsCfgPanicCompletionProvider` (`rover-ide`) and `RsCfgFeatureCompletionProvider` (`rover-toml`).

---

## 4. Subsystem Mapping Summary

| intellij-rust Subsystem | Rover Crate | Module Path | Notes |
|---|---|---|---|
| `stdext`, `util` (queue), `RsBundle`, `openapiext` (core), `ide.experiments`, `ide.icons`, `ide.colors.RsColors`, `ide.settings.{RsCodeInsightSettings,RsProjectCodeInsightSettings}` | `rover-base` | `stdext`, `task_queue`, `bundle`, `openapiext`, `experiments`, `icons`, `colors`, `settings` | Pure primitives; Swing/Jackson dropped |
| `RustLexer.flex`, `lang.core.lexer`, `RustParser.bnf`, `lang.core.parser`, pure token/literal/escape/doc syntax (`RsDocElementTypes`, `RsDocCommentElementType`), `RsNamesValidator` | `rover-syntax` | `lexer`, `generated`, `parser`, `token_type`, `literal`, `escapes`, `doc_syntax`, `names_validator`, `toml_syntax` | AST (`generated/`) & parser (`parser/generated_parser.rs`) emitted by `rover-grammar-gen` |
| `cargo.{project,toolchain,util}`, `CargoConfig`, `CfgOptions` | `rover-cargo` | `cargo`, `project::*`, `toolchain::*`, `util`, `manifest_edit` | Swing panels, WSL Java bridge, ExternalSystem dropped |
| IntelliJ Platform (`Project`, `CachedValuesManager`, `ProjectCache`, `StubIndex`, `MessageBus`, `Document`) | `rover-db` | `db`, `revision`, `cache`, `files`, `stubs`, `index`, `edit`, `events`, `services`, `macro_overlay` | Purpose-built incremental DB |
| `lang.core.{psi,stubs,crate,resolve,resolve2,macros,types,dfa,thir,mir}`, `lang.doc`, `lang.utils`, `ide.{presentation,utils.checkMatch,injected}`, `ide.utils.import.{ImportCandidate,ImportContext,ImportCandidatesCollector,UseItemWrapper}`, `lang.core.completion.Utils` | `rover-core` | `psi`, `stubs`, `crate_`, `resolve`, `resolve2`, `macros`, `types`, `dfa`, `thir`, `mir`, `doc`, `utils`, `presentation`, `import`, `check_match`, `injected` | Full semantic fidelity; `RsDiagnostic` decoupled from `ide::fixes` |
| `lang.core.completion`, `ide.{annotator,fixes,inspections,intentions,refactoring,formatter,typing,folding,structure,hints,docs,navigation,search,lineMarkers,highlight,commenter,wordSelection,surroundWith,template,ssr,todo,actions,utils}`, `RsDefaultValueBuilder`, headless `cargo.runconfig.{filters,test,command}` | `rover-ide` | `framework`, `completion`, `annotator`, `commenter`, `docs`, `fixes`, `folding`, `formatter`, `highlight`, `hints`, `inspections`, `intentions`, `line_markers`, `navigation`, `refactoring`, `runconfig`, `search`, `settings`, `ssr`, `structure`, `surround_with`, `template`, `todo`, `typing`, `utils`, `word_selection`, `actions` | Headless IDE engine; refactoring dialogs abstracted via `RefactoringUi` |
| `org.rust.toml.*` | `rover-toml` | `toml`, `completion`, `crates::local`, `inspections`, `intentions`, `json_schema`, `resolve`, `search` | Uses `rover-syntax::toml_syntax` |
| `src/test/kotlin/org/rust/{RsTestBase,FileTree,...}` | `rover-test-harness` | `fixture`, `file_tree`, `markers`, `descriptors`, `harness`, `util` | Mechanical test base oracle |
| `src/test/kotlin/org/rust/**` (~700 test files) | `rover-tests` | `tests/{syntax,cargo,core,ide,toml}.rs` | 5 integration test binaries |

---

## 5. Dropped & Deferred Areas

### Dropped (`action: "drop"` in `mapping_rules.json`)
Only truly JVM/IntelliJ-platform-specific modules are dropped:
- **Sub-plugins**: `clion/`, `debugger/`, `coverage/`, `ml-completion/`, `grazie/`, `js/`, `idea/`, `copyright/`, `intelliLang/`, `duplicates/` — tied to other JetBrains products/plugins; Zed provides native DAP debugging, git blame, etc.
- **Build hacks**: `grammar-kit-fake-psi-deps/` — only existed for Grammar-Kit's Gradle build; replaced by `rover-grammar-gen`.
- **IntelliJ Platform UI & Framework Glue**: Swing settings/configurable panels (`cargo/project/configurable`, `ide/settings/*Options`, `ide/colors/RsColorSettingsPage`, `ide/folding/RsCodeFoldingOptionsProvider`, `ide/formatter/settings/*Panel`), IntelliJ RunConfiguration/BuildTool/ExecutionEnvironment UI (`cargo/runconfig/*` except pure filters and headless test/exec discovery), Evcxr REPL Swing console (`ide/console`), New Project Wizard (`ide/newProject`, `ide/module`), Project View / Focus Mode / Tab Title / Dynamic Plugin / Trust / Spellchecker / Status Bar / Balloon Notification Swing providers, IntelliJ `WSLDistribution` Java bridge (Zed uses remote SSH/WSL servers natively), Jackson XML/JSON serializers (replaced by `serde`), and JUnit4 test runners.

### Deferred to GPUI (`action: "defer-ui"` in `mapping_rules.json`)
25 interactive UI files are deferred to Phase 5 (`crates/rover_ui` in Zed using GPUI), while **100% of their underlying semantic engines and tests are ported in `rover-ide`**:
- `cargo/project/toolwindow/*` (Cargo workspace tree & feature toggle panel)
- `ide/actions/macroExpansion/RsShowMacroExpansionActions.kt` & `RsShowMacroExpansionGroup.kt` (Macro expansion preview pane)
- `ide/actions/ui/CargoNewCrateDialog.kt` (New Cargo Crate modal)
- Refactoring dialogs & choosers: Change Signature dialog, Extract Function dialog & parameter table, Extract Struct Fields dialog, Inline Function/Value/TypeAlias dialogs, Move Items/Files dialogs & member tree, Introduce Constant/Parameter choosers, Generate/Implement Members chooser dialogs, Expression/Occurrences chooser, Suggested Refactoring popup, and in-place variable introducer.

Every refactoring engine in `rover-ide` accepts a `RefactoringUi` trait (matching `intellij-rust`'s own `MOCK` UI interfaces), so tests run headlessly with `MockRefactoringUi` and Zed's GPUI UI drives the exact same engine over LSP.

### Deferred to Performance & Integration Phase (`action: "defer"`)
24 slow/benchmark tests (`org/rustPerformanceTests/*` and toolchain-dependent `org/rustSlowTests/*`) are deferred to Phase 6 (Integration & Performance QA).

---

## 6. Zed Integration Design (Phase 5)

Rover integrates into the Zed fork as an out-of-process LSP binary (`rover-lsp`) plus a thin GPUI extension crate (`crates/rover_ui`):

1. **Why out-of-process `rover-lsp`?**
   - Isolates heavy analysis memory/CPU and proc-macro child processes from Zed's GPUI render thread.
   - Keeps `rover/` completely independent of GPUI (fast builds, headless testing, reusable as a standalone Rust language server).
   - Works seamlessly with Zed's existing remote development (SSH/WSL/Docker) because Zed already proxies LSP servers over remote connections.
2. **LSP Adapter in Zed (`crates/languages/src/rust.rs`)**:
   - Registers `RoverLspAdapter` (server name `"rover"`, launching bundled/built `rover-lsp` binary) alongside existing `RustLspAdapter` (`"rust-analyzer"`), configured as the default Rust language server in the fork with a setting to fall back to `rust-analyzer` if requested.
   - Reuses Zed's existing `experimental/serverStatus` health notifications and flycheck commands in `crates/project/src/lsp_store/rust_analyzer_ext.rs` (generalizing adapter registration to also listen for `"rover"`).
3. **Standard LSP 3.17 Coverage**:
   - Diagnostics (`publishDiagnostics`), Completion (`completion` + `completionItem/resolve`), Hover (`hover`), Signature Help (`signatureHelp`), Go to Definition / Type Definition / Implementation / References, Document Highlights, Document & Workspace Symbols, Code Actions (quick fixes + intentions + non-interactive refactorings), Code Lens (line markers & code vision), Formatting / Range / On-Type Formatting, Rename + Prepare Rename, Folding Ranges, Selection Ranges (word selection), Semantic Tokens (annotator highlighting), Inlay Hints (type, parameter, chaining, value hints), and Call Hierarchy.
4. **Custom `rover/*` LSP Extensions & GPUI UI (`crates/rover_ui`)**:
   - `rover/expandMacro` → opens a read-only GPUI preview tab showing single-step or recursive macro expansion.
   - `rover/gotoSuper` → jumps to super trait method or parent module.
   - `rover/joinLines`, `rover/moveStatement`, `rover/surroundWith` → editor keybound commands returning `WorkspaceEdit`.
   - `rover/refactoring/prepare` & `rover/refactoring/apply` → two-phase protocol: `prepare` returns a typed JSON schema (e.g. `ExtractFunctionSpec`, `ChangeSignatureSpec`, `MoveItemsSpec`, `MemberChooserSpec` with conflicts & defaults); `crates/rover_ui` renders a native GPUI modal dialog; on confirm, `apply` returns the `WorkspaceEdit` + file operations.
   - `rover/cargo/workspace` & `rover/cargo/refresh` → powers a GPUI Cargo workspace panel with package/target listing and feature flag checkboxes.
   - `rover/externalLinter/run` → triggers on-demand `cargo check`/`clippy` diagnostics.
   - `rover/ssr` → Structural Search & Replace panel.

---

## 7. Test Harness Design (`rover-test-harness` & `rover-tests`)

The ~700 ported `intellij-rust` tests are our primary correctness oracle.

### Fast Linking: 5 Integration Test Binaries
Rather than one Cargo test binary per file (which would link 700 binaries and take minutes per run), all ported tests live in `rover/crates/rover-tests/` under **5 integration test binaries**:
- `tests/syntax.rs` → `syntax::{lexer, parser}`
- `tests/cargo.rs` → `cargo::{project, toolchain, util, commands, ansi}`
- `tests/core.rs` → `core::{psi, ext, stubs, resolve, resolve2, macros, type_, dfa, mir, doc, utils, stdext}`
- `tests/ide.rs` → `ide::{completion, annotator, inspections, intentions, refactoring, formatter, hints, folding, typing, docs, navigation, search, structure, line_markers, highlight, commenter, word_selection, surround_with, template, ssr, todo, actions, colors, runconfig}`
- `tests/toml.rs` → `toml::{completion, crates, inspections, intentions, resolve, search}`

Agents run targeted subsets in seconds, e.g.:
```bash
cd rover && cargo test -p rover-tests --test core resolve::rs_resolve_test
```

### Mechanical Fixture Compatibility (`rover-test-harness`)
`rover-test-harness` faithfully reproduces `RsTestBase` semantics:
- **Inline Markers**: `/*caret*/`, `<caret>`, `<selection>...</selection>`, `//^ [expected_data]` (aligned to the token on the line above), `//X` (expected resolve target on the line above), and XML highlight tags (`<error descr="...">`, `<warning>`, `<weak_warning>`, `<info>`, `<hint text="..."/>`).
- **Multi-File Fixtures (`file_tree_from_text`)**: Parses `//- path/to/file.rs` blocks into an in-memory `Vfs` + `TestCargoProjectsServiceImpl` + `CrateGraphService`.
- **Stub-Only Enforcement**: `stub_only_resolve` and `stub_only_type_infer` install `db.set_ast_load_filter(|file| file == file_with_caret)` so any accidental AST load on another file panics the test immediately.
- **Test Configuration Builder**: Replaces JUnit annotations (`@MockEdition`, `@MockAdditionalCfgOptions`, `@MockCargoFeatures`, `@ProjectDescriptor`, `@WithExperimentalFeatures`, `@CheckTestmarkHit`, `@WithDisabledMacroExpansion`, `@BatchMode`) with a fluent `TestConfig` builder on `RsTestBase`.
- **Test Wrapping (`TestWrapping`)**: Supports running resolve/type/completion tests both bare and wrapped inside `macro_rules!` / `mod` / `fn` contexts just like `intellij-rust`.
