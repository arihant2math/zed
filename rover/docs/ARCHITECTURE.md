# Rover Architecture

Rover is a Rust code intelligence engine ported from **intellij-rust** (MIT) and the subset of the **IntelliJ Platform** (Apache-2.0) it depends on, built in pure Rust and integrated into a fork of the **Zed** editor.

This document describes the implemented architecture and is binding for all work on Rover. Every crate boundary, platform abstraction, data representation, concurrency invariant, cross-layer seam, and integration contract defined here must be followed without unilateral deviation. `rover/README.md` is the maintainer quick start.

---

## 1. Workspace Layout & Licensing

Rover lives inside the Zed fork as an independent Cargo workspace under `rover/`, buildable and testable with zero GPUI or Zed dependency:

```text
rover/
├── Cargo.toml                 # Standalone Cargo workspace (resolver = "2", edition = "2024")
├── clippy.toml                # Rover's own Clippy config (Zed's root clippy.toml does not apply)
├── README.md                  # Maintainer quick start
├── LICENSE-MIT                # Ported from ~/src/intellij-rust/LICENSE
├── NOTICE-APACHE              # Derived from ~/src/intellij-community/NOTICE.txt (Apache-2.0)
├── docs/                      # This document, CONVENTIONS.md and the other design/QA/perf docs
├── plan/                      # Machine-readable crate, mapping, and task plans
├── testdata/intellij/         # intellij-rust test corpus extracted to JSON
├── tools/                     # corpus.sh, qa/ (real-world QA), bench/ (scoreboard vs rust-analyzer)
└── crates/
    ├── rover-base/            # Core primitives, VFS, RsBundle, compiler-info JSON, cancellation, colors, settings, stdext
    ├── rover-grammar-gen/     # Grammar-Kit BNF -> Rust syntax/AST/parser/PSI-accessor generator
    ├── rover-syntax/          # Lossless green/red tree, SyntaxEditor, Rust & TOML lexers/parsers/AST, doc syntax
    ├── rover-cargo/           # CargoWorkspace, toolchain discovery, cargo metadata, settings, manifest_edit
    ├── rover-db/              # Incremental query DB, CachedValue, ProjectCache, StubIndex, Document edits
    ├── rover-core/            # PSI handles/mixins, stubs, crate graph, resolve2, macros, types, MIR/DFA, import
    ├── rover-ide/             # Headless IDE features (completion, inspections, fixes, refactorings, runconfig, actions...)
    ├── rover-toml/            # Cargo.toml completion, resolution, inspections, local crates index
    ├── rover-test-harness/    # RsTestBase, marker/FileTree/golden/JSON-corpus harness, PrebuiltStdlib
    ├── rover-tests/           # Ported test suite (5 fast-linking integration test binaries)
    └── rover-lsp/             # Standalone LSP 3.17 + standard & rover/* server binary
```

Layout & licensing rules:
- **Standard `src/lib.rs` crate roots**: Every library crate in the standalone `rover/` workspace uses standard `src/lib.rs` (required by `~/port/tools/expand.py` and `scaffold.py`), intentionally diverging from Zed's `[lib] path = "<crate>.rs"` guideline. Never create `mod.rs` files anywhere inside `rover/`.
- `rover/LICENSE-MIT` preserves intellij-rust's MIT license notice.
- `rover/NOTICE-APACHE` preserves the Apache-2.0 notice for platform concepts derived from IntelliJ Community.
- **Mandatory traceability header**: Every Rust file that ports one or more Kotlin files MUST start with `//! Ported from intellij-rust: <relative-path>` (one line per ported Kotlin file). The port tooling (`~/port/tools/expand.py`) scans these headers to know which Kotlin files are already ported. When a ported file is split into submodules, the header stays on the parent `<stem>.rs`.
- **Lints**: `rover/clippy.toml` is the workspace Clippy configuration; the workspace builds with zero rustc and Clippy warnings (`cargo clippy --workspace --all-targets -- -D warnings`) and is `cargo fmt` clean.

---

## 2. Crate Graph & Dependency Order

The 11 crates form a strict DAG (see `rover/plan/crates.json`):

```text
rover-grammar-gen (standalone codegen tool; targets rover-syntax's pinned syntax ABI)

rover-base
  └── rover-syntax
        └── rover-cargo
              └── rover-db
                    └── rover-core
                          └── rover-ide
                                ├── rover-toml
                                │     └── rover-lsp
                                └── rover-test-harness
                                      └── rover-tests (also depends on rover-toml)
```

### Why These Exact Crate Boundaries?

Static import analysis of `intellij-rust` (1,439 main Kotlin files; 1,193 ported) shows that inside the semantic engine (`org.rust.lang.core.*`), `psi.ext` ↔ `stubs` ↔ `crate` ↔ `resolve` ↔ `resolve2` ↔ `macros` ↔ `types` ↔ `dfa` ↔ `thir` ↔ `mir` have hundreds of mutual calls (it was a single JVM module). Splitting those into separate Cargo crates would force awkward trait-object inversions across hundreds of files and break deterministic parallel porting.

Instead, Rover cuts along the **genuinely acyclic architectural layers**:

1. **`rover-base`**: Zero language or UI dependencies. Holds `TextSize`/`TextRange`/`LineIndex`, interned IDs (`FileId`, `TreeId`, `CratePersistentId`, `MacroCallId`, `StubId`), `CancellationToken`, `UserDataMap`, `ModificationTracker`, `Vfs`, `RsBundle`/`RsTomlBundle`, embedded runtime resources (`compiler-info/{builtin-attributes,compiler-features}.json`, templates, `META-INF` registration metadata), `RsExperiments`, `IconKind`, `RsColor` (`colors`), pure code-insight settings (`RsCodeInsightSettings`, `RsProjectCodeInsightSettings`), `NotificationSink`, `Testmark` (`openapiext::testmark`), `TaskQueue`, `Graph`, `stdext`, and non-PSI `openapiext`.
2. **`rover-grammar-gen`**: Standalone CLI/library that parses `RustParser.bnf` and emits three independent optional targets: AST/syntax-kind files (`--out-ast`), parser code (`--out-parser`), and stub-aware `PsiNode<N>` child accessors (`--out-psi-accessors`).
3. **`rover-syntax`**: Pure lossless green/red syntax trees (`TreeId`, `TreeOrigin`, `NodeKey`), `SyntaxEditor`, Rust lexer (`unicode-ident`), generated Rust AST (`src/generated/` using zero-alloc `AstChildren<N>` iterators) and generated Rust parser + `RustParserUtil` (`src/parser/`), literal/escape/identifier/RustDoc syntax helpers (`pulldown-cmark` + pure `SyntaxKind` nodes), `PsiPattern`, `TextEdit`, and lossless TOML syntax (`TomlFile`, `TomlTable`, etc.). Zero semantic or Cargo dependencies.
4. **`rover-cargo`**: Cargo workspace model (`CargoWorkspace`, `Package`, `Target`, `Edition`, `CfgOptions`, `FeatureGraph`, `StandardLibrary`), toolchain discovery, `cargo metadata` parsing, `Cargo`/`Rustc`/`Rustup`/`Rustfmt` tool runners, `DownloadResult`, `CargoPatch`, `CargoProjectsService` (production + test), project settings, and pure `Cargo.toml` manifest editing (`manifest_edit`).
5. **`rover-db`**: The incremental query database and IntelliJ platform replacement (`RoverDb`, revision trackers with pluggable `StructureChangeClassifier`, per-`TreeId` partitioned `CachedValue` memoization, `ProjectCache`, `set_dumb_mode`, lazy AST cache with `AstLoadGuard`, `StubTree` carrying `SyntaxNodePtr`, compact incremental `StubIndex`/`FileBasedIndex`, `Document`/`WorkspaceEdit`/`PsiTransaction`, `EventBus`, `ServiceRegistry`, `MacroExpansionOverlay`).
6. **`rover-core`**: All Rust semantic analysis (`psi` dual Stub/AST `PsiNode<N>` handles + generated stub-aware child accessors + 108 `psi::ext` mixins + `completion_utils::original_or_self`, `stubs` + 8 stub indices + `RsAliasIndex`, `crate_`, `resolve`, `resolve2`, two-phase `macros`, Arc-interned `types`, `dfa`, `thir`, `mir`, `doc`, `utils`). Also houses pure semantic modules that `intellij-rust` placed under `ide/` even though `lang/` depends on them: `presentation` (`Ty::render`, `RsPsiRenderer`), `import` (`ImportCandidate`, `ImportContext`, `ImportCandidatesCollector`, `UseItemWrapper`, `RsImportHelper`), `check_match` (match exhaustiveness), `injected` (doctest metadata), and `RsWithMacrosProjectScope`. `RsDiagnostic` is a pure data struct in `rover-core::utils::rs_diagnostic` carrying `FixDescriptor` values; quick-fix instantiation happens in `rover-ide`.
7. **`rover-ide`**: All headless IDE features (completion + `variants_collector`, annotators, quick fixes, inspections, intentions, refactorings + headless `*Ui` traits/candidate finders, formatter, typing handlers, folding, structure view, inlay hints, docs, goto navigation, find usages, line markers, highlighting, commenter, word selection, surround-with, postfix templates, SSR, TODO search, `RsDefaultValueBuilder`, non-UI editing/diagnostic/playground/crate-creation actions, headless Cargo runconfig engine [target/test/bench runnables, command-line building, CLI completion, libtest & cargo JSON build event parsers, console link filters], crate name validation/templates, and console folding/REPL fragment context). Zero GUI dependency.
8. **`rover-toml`**: `Cargo.toml` intelligence (completion, local crates.io index via `git` CLI / sparse index cache, inspections, intentions, cross-language `Cargo.toml` ↔ Rust resolution, find usages, line markers, and bundled `Cargo.toml` JSON schema).
9. **`rover-test-harness`**: Complete `RsTestBase` & fixture harness (markers, `FileTree`, data-driven JSON corpus runner over `rover/testdata/intellij/`, external golden serializers, process-global `PrebuiltStdlib`, pluggable `TestEngineHooks`).
10. **`rover-tests`**: Separate crate holding all **714** ported test files (+ **24** harness files in `rover-test-harness` = **738** total ported test files) across 5 integration test binaries (`syntax`, `cargo`, `core`, `ide`, `toml`). Keeping `rover-tests` downstream of `rover-test-harness` completely eliminates Cargo dev-dependency cycles.
11. **`rover-lsp`**: Standalone LSP 3.17 + Zed-compatible standard extensions + `rover/*` server binary speaking Content-Length JSON-RPC over stdio (zero external `lsp-server` dependency).

---

## 3. Platform Replacements

### 3.1 Lossless Green/Red Syntax Tree & Canonical PSI Identity (`rover-syntax` + `rover-core`)

Replaces IntelliJ's `ASTNode` / `TreeElement` / `PsiElement` tree with a custom lossless green/red tree modeled on `rowan` and `rustc`/rust-analyzer:

- **Green Tree** (`GreenNode`, `GreenToken`, `GreenElement`): Immutable, position-independent, structurally shared via `triomphe::Arc` with `SmolStr` token text and `u16` `RawSyntaxKind` (shared by both Rust `SyntaxKind` and TOML `TomlSyntaxKind`). Supports `GreenLazyNode` chameleon payloads for lazy block/macro-body parsing so stub construction never needs to retain full function bodies.
- **Red Tree & Full `TreeOrigin`** (`SyntaxNode`, `SyntaxToken`, `SyntaxElement`): Lightweight parent-linked facade over `GreenNode` caching absolute `TextRange` and carrying a pointer to `TreeRoot`. Every tree has a unique `TreeId(u64)`: physical files map deterministically via `TreeId::from_file(FileId)`, while ephemeral trees allocate monotonic IDs (`TreeId::next_ephemeral()`). `TreeRoot` stores `UserDataMap` and full `TreeOrigin`:
  - `Physical(FileId)`
  - `MacroExpansion { tree_id: TreeId, file_id: Option<FileId>, call_tree: TreeId, call_ptr: SyntaxNodePtr }`
  - `CodeFragment { tree_id: TreeId, context_tree: TreeId, context_ptr: SyntaxNodePtr, kind: CodeFragmentKind }` (preserves the exact enclosing `RsElement` context so completion/refactoring fragments see local variables, type params, and inner imports)
  - `Doctest { tree_id: TreeId, host_file: FileId, host_range: TextRange }`
  - `Synthetic { tree_id: TreeId }`
- **Canonical Stable Identity (`SyntaxNodePtr` & `NodeKey`)**:
  - `SyntaxNodePtr { raw_kind: RawSyntaxKind, range: TextRange }` (`Copy + Eq + Hash + Send + Sync`) resolves back to a `SyntaxNode` in $O(\text{depth})$.
  - `NodeKey { tree_id: TreeId, ptr: SyntaxNodePtr }` uniquely identifies any syntax or stub node across physical files, macro expansions, code fragments, doctests, and synthetic trees.
- **Dual Stub/AST Handles (`PsiNode<N>` in `rover-core`)**:
  - Mirrors IntelliJ's `StubBasedPsiElementBase`: `PsiNodeRepr::Ast(N)` or `PsiNodeRepr::Stub { file_id: FileId, stub_id: StubId, ptr: SyntaxNodePtr }`.
  - Every `StubNodeData` records its `ptr: SyntaxNodePtr` at stub-build time.
  - **`PartialEq`, `Eq`, and `Hash` on `PsiNode<N>` and all `AnyRs*` enums are implemented strictly via `NodeKey`** (`TreeId::from_file(file_id)` + `ptr` in `Stub` mode; `syntax.node_key()` in `Ast` mode). Consequently, `PsiNode::Ast(x) == PsiNode::Stub(x)` and hashes identically **without needing `&RoverDb`**, preventing silent unification, trait-lookup, and cache mismatches.
  - Reading stub-indexed fields reads directly from `db.file_stub(file_id)` **without loading or parsing the full AST**. Calling `.syntax(db)` transparently loads the AST and enforces `AstLoadGuard` (so `stubOnlyResolve` and `stubOnlyTypeInfer` tests fail immediately if code accidentally forces an AST load on another file).
- **BNF Parser & Accessor Generator (`rover-grammar-gen`)**: Parses `~/src/intellij-rust/src/main/grammars/RustParser.bnf` directly and emits **three independent optional targets** (each runnable separately):
  - `--out-ast rover/crates/rover-syntax/src/generated/`:
    - `syntax_kind.rs` (`SyntaxKind` enum for all tokens, doc tokens, and composite nodes)
    - `nodes.rs` (typed AST wrapper structs with zero-alloc `AstChildren<N>` iterators for repeated children, `extends` sum enums like `RsExpr`/`RsPat`/`RsTypeReference`, and `implements` marker traits)
    - `stub_kinds.rs` (const metadata table for all 176 stubbed rules)
  - `--out-parser rover/crates/rover-syntax/src/parser/generated_parser.rs`:
    - Recursive-descent + Pratt expression parser operating on `PsiBuilder`, faithfully preserving `pin`, `recoverWhile`, `left`/`inner`/`upper`, `meta`, edge token binders, `external` hooks into `crate::parser::rust_parser_util::*`, and **all** `extraRoot` entry points (`File`, `MacroBody`, `MacroArgument`, and all 6 `*CodeFragmentElement` rules).
  - `--out-psi-accessors rover/crates/rover-core/src/psi/generated_accessors.rs`:
    - Stub-aware child accessors (`fn <child>(&self, db: &RoverDb) -> Option<PsiNode<RsChild>>` and `fn <child>_list(&self, db: &RoverDb) -> Vec<PsiNode<RsChild>>`) on `PsiNode<RsFoo>` for every stubbed rule, dispatching to `StubTree` child iteration in `Stub` mode (zero AST load) and `SyntaxNode` child lookup in `Ast` mode.

Generated files are checked into `rover/crates/`. They were produced from the upstream `RustParser.bnf` and have since been extended by hand for newer Rust syntax (`safe`/`unsafe extern` items, `#[unsafe(..)]` attributes, `use<..>` precise capturing), so `cargo run -p rover-grammar-gen -- --check ...` now reports them as out of date and they must not be regenerated wholesale (see `rover/README.md`).

### 3.2 Incremental Query Database (`rover-db`) — Decision: Custom `RoverDb` over `salsa`

**Decision**: A purpose-built incremental query database (`RoverDb` in `rover-db`) modeled on IntelliJ's modification trackers + `CachedValuesManager` and rust-analyzer's snapshot/cancellation model, rather than using `salsa`.

**Justification**:
1. **Semantic fit with `intellij-rust`**: `intellij-rust`'s incrementality is designed around coarse monotonic modification trackers (`rustStructureModificationTracker` intentionally NOT invalidated by function-body edits), stateful incremental `DefMapService` patching, `CachedValuesManager` with `RecursionManager` cycle breaking, and out-of-process stateful proc-macro expansion.
2. **Avoids `salsa` impedance mismatch**: `salsa` requires strictly pure queries with `Clone + Eq + Hash` inputs/outputs, which would force rewriting `DefMapService`, `MacroExpansionManager`, `RsInferenceContext`, and `StubIndex` instead of faithfully porting their proven semantics.
3. **Memory & performance control**: Per-`TreeId` cache partitioning, compact `StubIndex` buckets, Arc-interned `Ty`, and bounded eviction keep memory flat on large workspaces.

#### Core `RoverDb` Mechanics

- **Revisions (`DbRevisions`) & `StructureChangeClassifier`**:
  - `global_rev: AtomicU64` — bumped on every write transaction.
  - `rust_structure_rev: AtomicU64` — bumped ONLY on structural Rust changes outside function bodies (matches `RsPsiManager.rustStructureModificationTracker`). Determined by a `StructureChangeClassifier` callback registered on `RoverDb` by `rover-core::psi::rs_psi_manager`, invoked inside `apply_change(file_id, old_tree, new_tree, edits)` to check whether every edited byte range stays strictly inside a function/closure/const-body `BLOCK` without touching any item, macro call, or macro definition (or comparing old vs new `StubTree` plus macro-call ranges).
  - `deps_structure_rev: AtomicU64` — bumped only when non-workspace dependency/stdlib files change.
  - `psi_rev: AtomicU64` — bumped on any file content change.
  - `cargo_rev: AtomicU64` — bumped on Cargo project/workspace/cfg/feature changes.
  - Per-`FileId` `(content_rev, structure_rev)` stamps.
- **Per-`TreeId` Partitioned Caching (`db.cached(key, deps, compute)`) & `ProjectCache`**:
  - Every node/file-scoped `CacheKey` MUST embed `NodeKey` (or `TreeId`/`FileId`) — never bare `TextRange` — preventing cross-file cache collisions!
  - Node/file-scoped caches are partitioned in `DashMap<TreeId, FileCaches>` so editing a file or dropping an ephemeral `CodeFragment`/`Synthetic` tree clears stale entries in $O(1)$ without leaking orphaned keys. Project/crate-scoped caches live in a separate global map with stamp validation (`Deps` bitmask + `Revision`) and soft LRU eviction.
  - Protected by thread-local `recursion_guard` (with RAII drop guard so unwinding cleans up stacks cleanly).
- **Dumb Mode (`set_dumb_mode(bool)`)**:
  - Supports `@WithDumbMode` tests (28 occurrences): when enabled, index queries return empty / `IndexNotReady` matching IntelliJ's `DumbService`.
- **Service Registry (`db.service::<T>()`) & `EventBus`**:
  - Typed `Arc<dyn Any + Send + Sync>` service slots (`CargoProjectsService`, `RsPsiManager`, `CrateGraphService`, `DefMapService`, `MacroExpansionManager`, `ProcMacroApplicationService`) and synchronous broadcast channels (`CargoProjectsChanged`, `RustStructureChanged`, `RustPsiChanged`, `SettingsChanged`).
- **Arc-Interned Core Types (`rover-core::types`)**:
  - `Ty` is represented as `pub struct Ty(triomphe::Arc<TyData>)` with precomputed `TypeFlags` and a cached `u64` hash inside `TyData`, making `Clone` $O(1)$ and `Eq`/`Hash` fast-path during unification, folding, and `ObligationForest` caching. `Const` uses the same `Arc` wrapper pattern.

### 3.3 Stubs & Incremental Indices (`rover-db` + `rover-core`)

Replaces IntelliJ's `StubTree`, `StubIndex`, and `FileBasedIndex`:

- Every indexed Rust file computes a compact `StubTree` (`Vec<StubNodeData>` arena indexed by `StubId`) containing declaration-level structure (skipping function bodies unless `BlockMayHaveStubsHeuristic` detects local items/macros). Each `StubNodeData` records `ptr: SyntaxNodePtr` and `(children_start, children_len)` for zero-AST child traversal.
- `rover-db` maintains incremental per-file inverted indices with compact memory layout (NEVER nested `DashMap` inside `DashMap`):
  - **Forward map**: `FileId -> Vec<(IndexId, IndexKey, IndexValue)>`
  - **Inverted map**: `DashMap<(IndexId, IndexKey), IndexBucket>` where `IndexBucket` is `Small(SmallVec<[(FileId, SmallVec<[IndexValue; 2]>); 4]>) | Large(FxHashMap<FileId, SmallVec<[IndexValue; 2]>>)` (~48 bytes per key for typical symbols instead of ~4 KB per nested `DashMap`).
- On file edit, `rover-db` removes only that `FileId`'s prior entries and inserts its newly indexed entries. Queries filter by `GlobalSearchScope` (`AllScope`, `ProjectScope`, `WithMacrosScope`, `FileSetScope`).
- All 8 IntelliJ-Rust stub indices + 1 file-based index are preserved 1-to-1:
  1. `RsModulesIndex`
  2. `RsNamedElementIndex`
  3. `RsGotoClassIndex`
  4. `RsFeatureIndex`
  5. `RsCfgNotTestIndex`
  6. `RsImplIndex`
  7. `RsLangItemIndex`
  8. `RsMacroIndex`
  9. `RsAliasIndex`

### 3.4 Virtual File System (`rover-base::vfs`)

Replaces IntelliJ `VirtualFile` / `LocalFileSystem` / `LightVirtualFile`:

- Unified `Vfs` mapping normalized `VfsPath` (`Local(Utf8PathBuf)` | `Memory(String)` | `Macro(String)`) to a dense `FileId(u32)`.
- Three layers with overlay precedence: (1) unsaved editor/LSP buffer overlay, (2) `MacroExpansionOverlay` (`macro://...`), (3) local disk filesystem.
- In unit tests, the entire project lives in the `Memory` layer (zero disk I/O unless a test explicitly exercises real `cargo`/`rustc`).

### 3.5 Project Model (`rover-cargo` + `rover-core::crate_`)

Faithfully preserves IntelliJ-Rust's two-layer model:

1. **Cargo Layer (`rover-cargo`)**: `CargoProjectsService` → `CargoProject` → `CargoWorkspace` → `Package` → `Target` (`Edition`, `CfgOptions`, `FeatureGraph`, `StandardLibrary`). Acquired via `cargo metadata` (or `TestCargoProjectsServiceImpl` in tests).
2. **Crate Graph Layer (`rover-core::crate_`)**: `CrateGraphService` transforms `CargoWorkspace` targets into a topologically sorted DAG of `Crate`s (`CratePersistentId`, root `FileId`, `Edition`, `CfgOptions`, dependencies with cyclic dev-dependencies pruned, plus `FakeCrate` / `DoctestCrate` / `FakeDetachedCrate`).

### 3.6 Two-Phase Macro Expansion & Proc-Macro Expander (`rover-core::macros`)

- **Declarative (`macro_rules!`) & Builtin Macros**: Expanded purely in-process (`macros::decl`, `macros::builtin`).
- **Procedural Macros (derive, attribute, function-like)**: Expanded out-of-process via `ProcMacroServerPool` (`macros::proc`), maintaining a bounded pool (default 4) of `rust-analyzer-proc-macro-srv` / `rustc` `proc-macro-srv` child processes speaking the exact `FlatTree` JSON-lines protocol with API version negotiation, per-request timeout, and automatic respawn on crash.
- **Strict Two-Phase Storage Pipeline (no write-during-read inversion)**:
  1. **Read phase (`MacroExpansionSharedCache`)**: During read-locked `DefMap` construction (`DefCollector::expand_macros_in_parallel`), macro expansions are computed and memoized into a lock-free `DashMap<HashCode, Arc<CachedExpansion>>` (text + bidirectional `RangeMap`) with **zero `Vfs` or `StubIndex` mutation**.
  2. **Write phase (`MacroExpansionTask::flush_to_db`)**: Outside any `DbSnapshot`, a background flush task (or synchronous `update_in_unit_test_mode(db)` in tests) calls `db.apply_change(...)` to materialize virtual `FileId`s into `MacroExpansionOverlay` (`Vfs`) and index them into `StubIndex` so macro-generated items, impls, and modules are discoverable via `RsImplIndex`, `RsNamedElementIndex`, and `resolve2`.

### 3.7 Concurrency, Threading, and Unwind-Safe Cancellation

Replaces IntelliJ's `ReadAction` / `WriteAction` / `ProgressManager.checkCanceled()`:

- **Deadlock-Free Single-Writer / Multi-Reader Epoch Model**:
  - `RoverDb` coordinates write transactions via an epoch `parking_lot::RwLock<()>` paired with an active `CancellationSource`.
  - **Strict snapshot propagation (no nested reader re-locking)**: Because `parking_lot::RwLock` is writer-preferring, a Rayon task holding a read guard MUST NEVER block waiting for a child Rayon task that calls `db.snapshot()` (which would deadlock if a writer arrives in between). Instead, parallel sub-computations (`DefMapUpdater`, `DefCollector::expand_macros_in_parallel`) borrow `&DbSnapshot` across `rayon::scope` without re-acquiring the lock! `RoverDb::snapshot()` asserts in debug builds that the current thread does not already hold a `DbSnapshot`.
  - **Cancel-before-write**: `apply_change()` triggers `cancel_source.cancel()` **before** blocking on the write lock so active readers unwind immediately at their next `check_canceled_current()` point.
- **Cooperative Cancellation & Unwind Safety**:
  - Long loops call `rover_base::cancel::check_canceled_current()`, unwinding via `std::panic::resume_unwind(Box::new(Cancelled))` (caught cleanly at the query/LSP handler boundary and translated to LSP error `-32800 RequestCancelled` or `Err(Cancelled)`).
  - **Transactional `DefMap` commits**: Because `parking_lot::Mutex` does not poison on unwind, `DefMapService` builds every updated `CrateDefMap` into a local value and commits it to `DefMapHolder` atomically in a single non-cancellable step (clearing `changed_files` only *after* commit, never before).
  - **RAII unwind guards**: `with_cancellation_token`, `recursion_guard`, and `CancellableOnceLock` MUST use RAII `Drop` guards so cancellation unwinds never corrupt thread-local state or leave locks stuck.

### 3.8 Document Mutations (`SyntaxEditor` + `PsiTransaction`)

IntelliJ-Rust mutates PSI trees in place inside `WriteCommandAction` (`element.replace(...)`, `element.addAfter(...)`, `element.delete()`). Because Rover's green/red syntax tree is immutable, mutations use a two-level protocol:
- **`SyntaxEditor` (`rover-syntax::syntax_editor`)**: Modeled on `rust-analyzer`'s `syntax_editor`, `SyntaxEditor` accepts chained and nested mutations (`replace`, `delete`, `insert_before`, `insert_after`, `replace_all`) against an immutable tree, rewrites the affected green subtrees structurally, and compiles the result into a single unified non-overlapping `TextEdit` (with optional `reformat`). This eliminates overlapping-range panics across the 449 PSI mutation sites in `rover-ide`.
- **`PsiTransaction` (`rover-db::edit`)**: Accumulates `TextEdit`s and file operations into a `WorkspaceEdit`. When a multi-step refactoring needs an updated semantic AST mid-flight (e.g., rename + add import), `PsiTransaction::commit_to_db(db)` applies the edits via `db.apply_change`, re-parses incrementally, and re-resolves anchors cleanly. At the LSP boundary, the `WorkspaceEdit` is returned directly to Zed.

### 3.9 Cross-Layer Decoupling Seams

In `intellij-rust`, a single JVM module allowed a small number of upward calls from lower layers into higher layers. Rover eliminates every upward dependency via these exact seams:

1. **`RsDiagnostic`, `CompilerFeature`, `TypeInferenceWalker` (`rover-core` → `rover-ide`)**:
   - `rover-core::utils::rs_diagnostic` defines `RsDiagnostic` and `FixDescriptor` as pure data (no `LocalQuickFix`, `RsAnnotationHolder`, or `RsProblemsHolder`).
   - `rover-core::lang_core::compiler_feature` emits `RsDiagnostic` values directly; `rover-ide::annotator::diagnostic_fixes` attaches concrete `LocalQuickFix` instances when converting `RsDiagnostic` to `Annotation` / `ProblemDescriptor`.
2. **`RsImportHelper` (`rover-core::import` ↔ `rover-ide::utils::import`)**:
   - `RsImportHelper.kt` (used by `RsDiagnostic.kt::getTypeReferencesInfoFromTys`) has zero `rover-ide` dependencies and is promoted directly into `rover-core::import` alongside `ImportCandidate`, `ImportContext`, `ImportCandidatesCollector`, and `UseItemWrapper` (all re-exported in `rover-ide::utils::import`). `importUtils.kt` remains in `rover-ide::utils::import`.
3. **`Processors.kt` (`rover-core::resolve::processors` ↔ `rover-ide::completion`)**:
   - All resolve processors, `filter_completion_variants_by_visibility`, and `should_hide_element_in_completion` live in `rover-core::resolve::processors`.
   - `collect_completion_variants` and `CompletionVariantsCollector` live in `rover-ide::completion::variants_collector`.
4. **Format-string parsing (`rover-core` name resolution vs `RsFormatMacroAnnotator`)**:
   - `rover-core::macros::builtin::format_parser` scans format strings for the arguments and identifiers they reference or capture (`scan_format_string`, `named_references`, `format_captures`), which name resolution needs.
   - The full specifier parser used for diagnostics (`parse_parameters`, `check_syntax_errors`, `build_parameters`) is private to `rover-ide::annotator::format::format_parser`, next to `RsFormatMacroAnnotator`. The two layers are deliberately separate.
5. **Cargo ↔ Core/DB/Runconfig (`rover-cargo` ↔ `rover-db`/`rover-core`/`rover-ide`)**:
   - `CargoProjectsService` / `CargoProjectImpl` / `TestCargoProjectsServiceImpl` / `CargoSettingsFilesService` invoke registered `CargoEventListener` callbacks (wired by `RoverDb::events()`) instead of importing `RsPsiManager`, `MacroExpansionManager`, or `ProcMacroServerPool`.
   - `Rustfmt` takes `(edition: Edition, path: &VfsPath, text: &str)` instead of `RsFile`.
   - `RustcSpan::is_valid(&self) -> bool` lives directly on `RustcSpan` in `rover-cargo::toolchain::impl_::rustc_message`.
   - `DownloadResult` (`InstallUtils.kt`), `CargoPatch` (`buildtool/Utils.kt`), `CargoProject::working_directory()`, and `CargoProjectsService::find_project_for_file()` live in `rover-cargo`, so `rover-cargo` never imports `rover-ide::runconfig`.
6. **Syntax ↔ Stubs & Doc PSI (`rover-syntax` ↔ `rover-core`)**:
   - `rover-syntax` owns pure `SyntaxKind` tokens and composite kinds (including `DOC_*` tokens in `rover-syntax::doc_syntax`) with zero references to `RsFileStub` / `RsPathStub`.
   - `RsDocCommentElementType` parses CommonMark via `pulldown-cmark` and emits pure `SyntaxKind` green nodes (`DOC_COMMENT`, `DOC_GAP`, `DOC_LINK_DESTINATION`) without referencing `rover-core::doc::psi`.
   - `RustParserDefinition` exposes pure syntax parsing entry points; REPL fragment context creation lives in `rover-ide::console::rs_console_code_fragment_context`.
7. **IDE ↔ TOML (`rover-ide` ↔ `rover-toml`)**:
   - `add_cargo_dependency`, `find_dependency_features`, and `toml_file` live in `rover-cargo::manifest_edit` (operating on `rover_syntax::toml_syntax::TomlFile`), so `AddTokioMainFix` (`rover-ide`) never imports `rover-toml`.
   - `RustStringLiteralInsertionHandler` lives in `rover-ide::completion::utils`, shared by `RsCfgPanicCompletionProvider` (`rover-ide`) and `RsCfgFeatureCompletionProvider` (`rover-toml`).
8. **TOML Local Crates Index & JSON Schema (`rover-toml`)**:
   - `CratesLocalIndexServiceImpl` reads crates.io sparse index cache files (`~/.cargo/registry/index/...`) or shells out to the `git` CLI (no JVM `jgit` / `git2` dependency).
   - Upstream `src/main/resources/jsonSchema/cargo.toml-schema.json` is 0 bytes (Gradle-generated); `rover-toml::json_schema` embeds a bundled Cargo.toml JSON schema directly.

---

## 4. Subsystem Mapping Summary

| intellij-rust Subsystem | Rover Crate | Module Path | Notes |
|---|---|---|---|
| `stdext`, `util` (queue), `RsBundle`, `openapiext` (core + `Testmark`), `ide.experiments`, `ide.icons`, `ide.colors.RsColors`, `ide.settings.{RsCodeInsightSettings,RsProjectCodeInsightSettings}`, `compiler-info/*.json` | `rover-base` | `stdext`, `task_queue`, `bundle`, `openapiext`, `experiments`, `icons`, `colors`, `settings` | Pure primitives & embedded runtime resources; Swing/Jackson dropped |
| `RustLexer.flex`, `lang.core.lexer`, `RustParser.bnf`, `lang.core.parser`, pure token/literal/escape/doc syntax, `RsNamesValidator`, `SyntaxEditor` | `rover-syntax` | `lexer`, `generated`, `parser`, `token_type`, `literal`, `escapes`, `doc_syntax`, `names_validator`, `syntax_editor`, `toml_syntax` | AST (`generated/`) & parser (`parser/generated_parser.rs`) emitted by `rover-grammar-gen` |
| `cargo.{project,toolchain,util}`, `CargoConfig`, `CfgOptions`, `InstallUtils`, `buildtool/Utils.kt`, `RsAnsiEscapeDecoder` | `rover-cargo` | `cargo`, `project::*`, `toolchain::*`, `util`, `manifest_edit` | Swing panels, WSL Java bridge, ExternalSystem dropped |
| IntelliJ Platform (`RoverDb`, `CachedValuesManager`, `ProjectCache`, `StubIndex`, `MessageBus`, `Document`, `DumbService`) | `rover-db` | `db`, `revision`, `cache`, `files`, `stubs`, `index`, `edit`, `events`, `services`, `macro_overlay` | Purpose-built incremental DB |
| `lang.core.{psi,stubs,crate,resolve,resolve2,macros,types,dfa,thir,mir}`, `lang.doc`, `lang.utils`, `ide.{presentation,utils.checkMatch,injected}`, `ide.utils.import.{ImportCandidate,ImportContext,ImportCandidatesCollector,UseItemWrapper,RsImportHelper}`, `lang.core.completion.Utils` | `rover-core` | `psi`, `stubs`, `crate_`, `resolve`, `resolve2`, `macros`, `types`, `dfa`, `thir`, `mir`, `doc`, `utils`, `presentation`, `import`, `check_match`, `injected` | Full semantic fidelity; stub-aware generated accessors; Arc-interned `Ty`; `RsDiagnostic` decoupled |
| `lang.core.completion`, `ide.{annotator,fixes,inspections,intentions,refactoring,formatter,typing,folding,structure,hints,docs,navigation,search,lineMarkers,highlight,commenter,wordSelection,surroundWith,template,ssr,todo,utils}`, non-UI `ide.actions`, `ide.newProject`, `ide.console`, `RsDefaultValueBuilder`, non-UI `cargo.runconfig.*` & Cargo CLI completion | `rover-ide` | `framework`, `completion`, `annotator`, `commenter`, `console`, `docs`, `fixes`, `folding`, `formatter`, `highlight`, `hints`, `inspections`, `intentions`, `line_markers`, `navigation`, `new_project`, `refactoring`, `runconfig`, `search`, `settings`, `ssr`, `structure`, `surround_with`, `template`, `todo`, `typing`, `utils`, `word_selection`, `actions` | Headless IDE engine; all non-UI runconfig/action/refactoring logic preserved; dialogs abstracted via `RefactoringUi` |
| `org.rust.toml.*` | `rover-toml` | `toml`, `completion`, `crates::local`, `inspections`, `intentions`, `json_schema`, `resolve`, `search` | Uses `rover-syntax::toml_syntax` |
| `src/test/kotlin/org/rust/{RsTestBase,FileTree,...}` (24 files) | `rover-test-harness` | `fixture`, `file_tree`, `markers`, `descriptors`, `harness`, `golden`, `json_runner`, `stdlib_cache`, `util` | Mechanical test harness + JSON corpus & golden runners |
| `src/test/kotlin/org/rust/**` (714 test files) | `rover-tests` | `tests/{syntax,cargo,core,ide,toml}.rs` | 5 integration test binaries |

---

## 5. Dropped & Deferred Areas

Policy: **Never discard engine logic just because it sat behind IntelliJ UI glue.** Every file is evaluated individually — non-UI logic is `port`, user-facing UI panels/dialogs/banners are `defer-ui` (rebuilt in GPUI in `crates/rover_ui`), and only pure JVM/IntelliJ/Swing plumbing is `drop`.

### Dropped (`action: "drop"` in `mapping_rules.json`)
- **Sub-plugins**: `clion/`, `debugger/`, `coverage/`, `ml-completion/`, `grazie/`, `js/`, `idea/`, `copyright/`, `intelliLang/`, `duplicates/` — tied to other JetBrains products/plugins.
- **Build hacks**: `grammar-kit-fake-psi-deps/` — replaced by `rover-grammar-gen`.
- **Pure IntelliJ Platform Plumbing**: Swing `Configurable`/settings panels (Zed uses JSON settings), IntelliJ `ProgramRunner`/`ExecutionEnvironment`/`RunContentDescriptor`/`Swing` run-config editors (while ALL non-UI `cargo/runconfig/` logic — target/test/bench producers, command configuration, test-arg patching, `CargoTestEventsConverter`, `RsBuildEventsConverter`, build context/result, console link filters, and Cargo CLI completion — is **ported**!), pure `AnAction`/`ToggleAction`/`RunAnythingProvider` menu glue (while ALL non-UI `ide/actions/` logic — join lines, movers, macro expansion, doctest enter handler, playground URL builder, crate creation, rustfmt, build, linter, refresh, GitHub issue formatter — is **ported**!), IntelliJ `WSLDistribution` Java bridge (Zed runs natively inside remote WSL/SSH servers), Jackson serializers (replaced by `serde`), `ModuleType`/ProjectView/FocusMode/TabTitle/DynamicPlugin/Trust/Spellchecker glue, and JUnit4 runners.

### Rebuilt in GPUI (`action: "defer-ui"` in `mapping_rules.json` — 25 files)
User-facing interactive UI panels, dialogs, and editor banners are not ported from Kotlin but rebuilt in `crates/rover_ui` (GPUI, see `ZED_INTEGRATION.md` §3), while **100% of their underlying semantic engines, headless `*Ui` interfaces, candidate finders, and `MOCK` test hooks are ported in `rover-ide`**:
- `cargo/project/toolwindow/*` (Cargo workspace tree & feature toggle panel)
- `ide/actions/macroExpansion/RsShowMacroExpansionGroup.kt` & `ide/actions/ui/CargoNewCrateDialog.kt` (Macro expansion preview tab & New Cargo Crate modal)
- `ide/newProject/ui/{RsNewProjectPanel,AddUserTemplateDialog}.kt` (New Rust Project modal)
- `ide/console/{RsConsoleRunner,RsConsoleView,RsConsoleCommunication,RsConsoleVariablesView}.kt` (Evcxr Rust REPL panel)
- `ide/status/RsExternalLinterWidget.kt` (Status bar linter widget backed by `experimental/serverStatus`)
- `ide/notifications/{NoCargoProjectNotificationProvider,MissingToolchainNotificationProvider,RsExternalLinterSlowRunNotifier}.kt` (Editor banner notifications)
- Pure Swing refactoring dialogs: `RsChangeSignatureDialog`, `ExtractFunctionParameterTablePanel`, `RsInlineFunctionDialog`, `RsInlineTypeAliasDialog`, `RsInlineValueDialog`, `RsMoveTopLevelItemsDialog`, `RsMoveFilesOrDirectoriesDialog`, `RsMoveMemberSelection`, `RsSuggestedRefactoringUI`, `RsInPlaceVariableIntroducer`.

### Slow & Performance Tests (`action: "defer"` — 34 test files)
Slow/benchmark and real-toolchain integration tests (`org/rustPerformanceTests/*`, `org/rustSlowTests/*` including `cargo/runconfig/` and `RsBuildActionTest`) were deferred during the main port. Their extracted cases live in `rover/testdata/intellij/` and run with the rest of the corpus; because `rustSlowTests` drive real `cargo`/`rustc` processes and are timing-dependent, they are not used as a regression gate. Real-world performance is measured with `rover/tools/bench/` instead (`PERF.md`).

---

## 6. Zed Integration

Rover integrates into the Zed fork as an out-of-process LSP binary (`rover-lsp`) plus a thin GPUI extension crate (`crates/rover_ui`). `ZED_INTEGRATION.md` is the detailed reference; this section summarizes the design:

1. **Why out-of-process `rover-lsp`?**
   - Isolates heavy analysis memory/CPU and proc-macro child processes from Zed's GPUI render thread.
   - Keeps `rover/` completely independent of GPUI (fast builds, headless testing, reusable standalone server).
2. **LSP Adapter & Settings in Zed (Rust + TOML)**:
   - `RoverLspAdapter` (`crates/languages/src/rover.rs`, server name `"rover"`) is registered in `crates/languages/src/lib.rs` for **both** `Rust` and `TOML` (`rover-lsp` only analyzes Cargo/Rust manifests among TOML files, so `rover-toml` receives `Cargo.toml` buffers). It delegates the Rust-specific presentation hooks (`process_diagnostics`, `diagnostic_message_to_markdown`, `label_for_completion`, `label_for_symbol`, `client_command`) directly to the unit struct `RustLspAdapter`, so the upstream `crates/languages/src/rust.rs` diff stays at a few lines (`is_opt_in_for` and `lsp_task_sources`).
   - `assets/settings/default.json` makes `rover` replace `rust-analyzer` by default without launching both servers simultaneously:
     ```json
     "Rust": { "language_servers": ["rover", "!rust-analyzer", "..."] },
     "TOML": { "language_servers": ["rover", "..."] }
     ```
     Users can opt back into `rust-analyzer` via standard Zed `language_servers` settings.
   - **`rover-lsp` binary discovery & packaging**: Lookup order in `RoverLspAdapter` (after the `lsp.rover.binary.path` setting): (1) `ROVER_LSP_PATH` environment variable, (2) sibling binary next to `zed` / `remote_server` executable (packaged alongside both local Zed and Zed's `remote_server`), (3) in debug builds, `rover/target/{release,debug}/rover-lsp` of a source checkout, (4) `rover-lsp` in `PATH`.
   - **Semantic token legend**: `crates/grammars/src/rust/semantic_token_rules.json` is aligned with `rover-lsp`'s `RsColor` semantic token types/modifiers so highlighting themes render identically.
3. **Standard LSP 3.17 + Zed's Existing Rust Extensions**:
   - Full LSP 3.17 coverage: Diagnostics, Completion + Resolve, Hover, Signature Help, Definition / Type Definition / Implementation / References, Document Highlights, Document & Workspace Symbols, Code Actions, Code Lens, Formatting / Range / On-Type Formatting, Rename + Prepare Rename, Folding Ranges, Selection Ranges, Semantic Tokens, Inlay Hints, and Call Hierarchy.
   - **Reuse Zed's existing Rust LSP extension methods & UI**: `rover-lsp` natively implements `rust-analyzer/expandMacro`, `experimental/parentModule`, `experimental/externalDocs`, `experimental/runnables` (backed by our ported `rover-ide::runconfig` producers & Zed's native Tasks!), `rust-analyzer/{run,cancel,clear}Flycheck`, and `experimental/serverStatus`. `crates/editor/src/rust_analyzer_ext.rs` and `crates/project/src/lsp_store/rust_analyzer_ext.rs` match both `"rover"` and `"rust-analyzer"`.
4. **Remote SSH/WSL/Docker Proxy + Custom `rover/*` Extensions (`crates/rover_ui`)**:
   - **Generic remote RPC proxy**: Zed's `LspStore` requires explicit `rpc::proto` definitions for every custom LSP method to work over SSH/WSL/Docker remote connections. ONE generic `proto::LspExtCustomRequest { project_id, language_server_id, method, params_json, is_notification }` (and response `proto::LspExtCustomResponse { result_json }`) in `crates/proto`, handled in `crates/project/src/lsp_store/rover_ext.rs`, proxies ALL `rover/*` custom methods over remote connections.
   - Custom `rover/*` methods (all proxied via `LspExtCustomRequest`):
     - `rover/expandMacro` (single-step & recursive expansion preview in GPUI tab)
     - `rover/gotoSuper` (super trait method / parent module)
     - `rover/joinLines`, `rover/moveStatement`, `rover/surroundWith`, `rover/shareInPlayground`
     - `rover/refactoring/prepare` & `rover/refactoring/apply` (two-phase typed JSON schema driving GPUI modal dialogs in `crates/rover_ui`)
     - `rover/cargo/workspace` & `rover/cargo/refresh` (GPUI Cargo workspace tree & feature flag panel)
     - `rover/ssr` (Structural Search & Replace panel)

---

## 7. Test Harness Design (`rover-test-harness` & `rover-tests`)

The **738** ported `intellij-rust` test files (and **11,576** extracted test methods in `rover/testdata/intellij/`) are our primary correctness oracle.

### Fast Linking: 5 Integration Test Binaries + Data-Driven JSON Corpus Runner
- All ported tests live in `rover/crates/rover-tests/` under **5 integration test binaries** (`tests/syntax.rs`, `tests/cargo.rs`, `tests/core.rs`, `tests/ide.rs`, `tests/toml.rs`), avoiding 700+ separate Cargo test links.
- **Data-Driven JSON Corpus Runner (`rover-test-harness::json_runner`)**: `rover/testdata/intellij/INDEX.md` already contains **11,576** extracted test methods from 694 Kotlin files, of which **91.7% (10,619)** are fully literal! `rover-test-harness` includes a data-driven JSON runner executing those 10,619 literal tests directly from `rover/testdata/intellij/*.json`, reserving hand-porting for the remaining ~8.3% non-literal tests and custom test bases.
- **638 External Golden Fixtures (`rover-test-harness::golden`)**: Loads external `.rs`/`.txt` golden fixtures directly from `~/src/intellij-rust/src/test/resources/` (226 MIR, 185 Parser, 58 Lexer, 58 Runconfig producer, 38 Formatter, 30 Folding, 28 Move, 6 Typing, 5 Stub, 3 Annotator) and provides IntelliJ-compatible PSI tree `.txt`, lexer `.txt`, stub `.txt`, and MIR dump serializers.
- **Process-Global `PrebuiltStdlib` & Proc-Macro Cache (`rover-test-harness::stdlib_cache`)**: Parses and stub-indexes Rust `core`/`alloc`/`std` **once per test binary** inside `LazyLock<Arc<PrebuiltStdlib>>` and mounts it read-only into each test's `RoverDb` in <1 ms (avoiding 568x stdlib re-indexing!), and pre-builds `~/src/intellij-rust/testData/test-proc-macros` once per test binary for `WithProcMacro*` descriptors.
- **Engine Decoupling via `TestEngineHooks`**: `rover-test-harness` does not depend on `rover-toml` and invokes semantic/IDE passes through the pluggable `TestEngineHooks` trait (`hooks.rs`; the default `UnwiredEngine` makes every engine operation unavailable). `rover-tests` implements it with `RoverEngine` (`rover-tests/src/engine.rs`), which plugs in the concrete `CrateGraphService`, `DefMapService`, `MacroExpansionManager`, `RsInferenceContext`, `rover-ide`, and `rover-toml` implementations.

### Mechanical Fixture Compatibility (`rover-test-harness`)
- **Inline Markers**: `/*caret*/`, `<caret>`, `<selection>...</selection>`, `//^ [expected_data]`, `//X`, and nested XML highlight tags (`<error descr="...">`, `<warning>`, `<weak_warning>`, `<info>`, `<hint text="..."/>`).
- **Multi-File Fixtures (`file_tree_from_text`)**: Parses `//- path/to/file.rs` blocks into an in-memory `Vfs` + `TestCargoProjectsServiceImpl`.
- **Stub-Only Enforcement & Dumb Mode**: `stub_only_resolve` / `stub_only_type_infer` install `db.set_ast_load_filter(|file| file == file_with_caret)`; `@WithDumbMode` toggles `db.set_dumb_mode(true)`.
- **Full `TestConfig` & 12 `RustProjectDescriptors`**: Supports every annotation (`@MockEdition`, `@MockAdditionalCfgOptions`, `@MockCargoFeatures`, `@ProjectDescriptor`, `@MockRustcVersion`, `@MinRustcVersion`, `@MaxRustcVersion`, `@SkipTestWrapping`, `@WithDumbMode`, `@WithExperimentalFeatures`, `@WithoutExperimentalFeatures`, `@WithExcludedPath`, `@BothEditions`, `@ExpandMacros`, `@WithDisabledMacroExpansion`, `@CheckTestmarkHit`, `@CheckTestmarkNotHit`, `@BatchMode`) and all 12 `RustProjectDescriptors.kt` variants.
- **Test Wrapping (`TestWrapping`)**: Runs resolve/type/completion tests both bare and wrapped inside `macro_rules!` / `mod` / `fn` contexts unless `.skip_test_wrapping()` is set.
