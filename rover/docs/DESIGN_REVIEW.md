# Rover Design Review

> **Status: Historical (Resolved).** This is the pre-implementation (Phase 0) review of the original
> design. Every P0 and P1 finding below was resolved in `ARCHITECTURE.md`, `CONVENTIONS.md` and the
> plan files before implementation started, a few through the alternatives listed in *Chief
> Architect Revision Response* at the end. For
> example, `PsiNode<N>` identity is canonical via `NodeKey` and stub-aware child accessors are
> generated. The present-tense problem statements describe the design as it was then, not the
> current codebase. `ARCHITECTURE.md` describes the implemented design.

**Scope reviewed**: `rover/docs/ARCHITECTURE.md`, `rover/docs/CONVENTIONS.md`, `rover/plan/{crates,phases,foundation_tasks,mapping_rules}.json`, cross-checked against `~/src/intellij-rust`, `~/port/plan/{inventory,packages}.json`, `rover/testdata/intellij/INDEX.md`, and Zed `crates/`.

**Bottom line**: The high-level crate layering (`rover-base` → `rover-syntax` → `rover-cargo` → `rover-db` → `rover-core` → `rover-ide` → `rover-toml`) and the decision to build a custom `RoverDb` rather than forcing `salsa` are sound. However, the design has **several P0 structural flaws** that will cause immediate deadlocks, cross-package compile failures, silent type-checker corruption, and wasted work if hundreds of parallel agents execute it as written. Every P0 and P1 item below should be resolved in the design docs and plan JSONs before starting Phase 1.

---

## P0 — Blockers (Will Break Parallel Execution or Require Rewrites)

### P0.1 `PsiNode<N>` breaks stub-only traversal AND `Eq`/`Hash` identity across `Ast` vs `Stub`

**Evidence**:
- `RustParser.bnf` has **176 stubbed rules** (`stubClass` / `elementTypeFactory`), and `StubImplementations.kt` is **2,249 LOC**. `intellij-rust` relies on Grammar-Kit generating stub-aware child accessors (`getStubOrPsiChild` / `getStubOrPsiChildren`) for every stubbed node (e.g., `RsStructItem.blockFields`, `RsNamedFieldDecl.typeReference`, `RsPath.typeArgumentList`, `RsFunction.valueParameterList`, `RsItemElement.outerAttrList`), plus 122 direct `greenStub`/`stubChild*` call sites across 50 files.
- `ARCHITECTURE.md` §3.1 and `CONVENTIONS.md` §3 put generated child accessors on `rover_syntax::generated::nodes::RsFoo(SyntaxNode)` (AST-only, no `&RoverDb`, no `StubTree`), while wrapping `PsiNode<N>` in `rover-core` with `Ast(SyntaxNode) | Stub { file_id, stub_id }`. `PsiNode<N>` has **no generated stub-aware child accessors**, so traversing any child of a stubbed node either cannot compile or calls `.syntax(db)` and panics `AstLoadGuard` (breaking 335 `stubOnlyResolve` + 121 `stubOnlyTypeInfer` tests).
- Worse, `PsiNode<N>` is stored inside `TyAdt.item`, `TyTypeParameter`, `BoundElement`, `ScopeEntry`, and as `HashMap`/`HashSet` keys (58 occurrences across 20 core files). With `Ast(SyntaxNode)` vs `Stub { file_id, stub_id }`, **`PsiNode::Ast(x) != PsiNode::Stub(x)` for the exact same declaration** — and `PartialEq`/`Hash` do not have `&RoverDb` to normalize one into the other. Unification, trait lookup, and type caches will silently fail whenever one side comes from an open file's AST and the other from `RsImplIndex` / `RsNamedElementIndex` stubs.

**Specific fix**:
1. **Canonical identity**: Store `ptr: SyntaxNodePtr` (`(RawSyntaxKind, TextRange)`) inside every `StubNodeData` (known at stub-build time) and inside `PsiNodeRepr::Stub { file_id, stub_id, ptr }`. Give every non-physical syntax tree (`CodeFragment`, `Synthetic`, in-memory `MacroExpansion`, `Doctest`) a unique monotonic `TreeId(u64)` in `TreeRoot`. Implement `PartialEq`/`Eq`/`Hash` on `PsiNode<N>` strictly by `(TreeId/FileId, SyntaxNodePtr)` so `Ast` and `Stub` handles to the same node are always equal and hash identically without `&RoverDb`.
2. **Generated stub-or-AST child accessors**: Have `rover-grammar-gen` emit a third target (or trait methods in `rover-core::psi::generated_accessors`) generating `fn <child>(&self, db: &RoverDb) -> Option<PsiNode<RsChild>>` and `fn <child>_list(&self, db: &RoverDb) -> Vec<PsiNode<RsChild>>` (or iterator) on `PsiNode<RsFoo>` for every stubbed rule, dispatching to `StubTree` child iteration in `Stub` mode and `SyntaxNode` child lookup in `Ast` mode.

---

### P0.2 `foundation_tasks.json` collides with `mapping_rules.json` (duplicate files & conflicting filenames)

**Evidence**:
- Every single file implemented by foundation tasks `F02`, `F03`, `F05`, `F06`, `F07`, `F09`, `F10`, `F11`, `F12`, `F13`, `F14` is **still marked `"action": "port"`** in `rover/plan/mapping_rules.json` (141+ files across `rover-base` [32f, 2,917 LOC], `rover-syntax` [27f, 3,058 LOC], `rover-cargo` [57f, 8,338 LOC], `rover-db` [1f], `rover-core::{psi,stubs,macros}`, `rover-ide::framework`, `rover-test-harness` [24f, 2,405 LOC]).
- Moreover, foundation tasks name files differently from `CONVENTIONS.md` §1.1's mechanical Kotlin-to-Rust rule:
  - `F11` creates `rover-core/src/psi/{file,psi_manager,psi_factory,code_fragment}.rs`, whereas `mapping_rules.json` + `CONVENTIONS.md` maps `RsFile.kt`, `RsPsiManager.kt`, `RsPsiFactory.kt`, `RsCodeFragment.kt` to `rs_file.rs`, `rs_psi_manager.rs`, `rs_psi_factory.rs`, `rs_code_fragment.rs`.
  - `F11` creates `rover-core/src/stubs/{stub_tree,stub_builder,indexing}.rs`, whereas `mapping_rules.json` maps `StubImplementations.kt` and `StubIndexing.kt` to `stub_implementations.rs` and `stub_indexing.rs`.
  - `F12` creates `rover-core/src/macros/{proc_client,expansion_fs}.rs`, whereas `mapping_rules.json` maps `macros/proc/*` (8 files) and `MacroExpansionFileSystem.kt` to `macros/proc/*` and `macros/macro_expansion_file_system.rs`.
  - `F03` creates `rover-base/src/testmark.rs`, whereas `mapping_rules.json` maps `openapiext/Testmark.kt` to `rover-base::openapiext` (`openapiext/testmark.rs`).

**Specific fix**:
1. Add `"action": "foundation"` (with `"task": "Fxx"`) in `mapping_rules.json` for every Kotlin file implemented by `F02`–`F14`, so the orchestrator never schedules Skeleton/Body tasks for foundation-owned files.
2. Align all foundation filenames with `CONVENTIONS.md` §1.1 (e.g., `rs_file.rs`, `rs_psi_manager.rs`, `rs_psi_factory.rs`, `rs_code_fragment.rs`, `stub_indexing.rs`, `macro_expansion_file_system.rs`, `macros/proc/*`) or explicitly document the exact mapped file path per rule in `mapping_rules.json`.

---

### P0.3 `F04` (`rover-grammar-gen`) runs in parallel with `F05` without a pinned ABI and never compiles its output

**Evidence**:
- `F04-grammar-generator` has `"deps": ["F01-workspace-scaffold"]` and runs in parallel with `F05-syntax-tree-core` (`"deps": ["F02-base-primitives"]`).
- `F04` must emit Rust code targeting `crate::ast_traits::{AstNode, support::*}`, `crate::builder::PsiBuilder`, and `crate::parser::rust_parser_util::*` — **none of which exist when `F04` runs**. Its verify command (`cargo test -p rover-grammar-gen`) only checks that the generator runs, never that the emitted Rust compiles.
- When `F06` (`--out-ast`) or `F07` (`--out-parser`) runs, any mismatch between `F04`'s generated code and `F05`'s `ast_traits.rs` / `builder.rs` **deadlocks the pipeline**: `F06` cannot edit `rover-grammar-gen` or `ast_traits.rs`, and `F07` cannot edit `rover-grammar-gen` or `builder.rs`.
- `F07`'s prompt also tells it to run `rover-grammar-gen --out-ast crates/rover-syntax/src/generated --out-parser ...` even though `src/generated/` is outside `F07`'s scope.
- `F04`'s prompt lists only `*CodeFragmentElement` + `File` as `extraRoot` entry points, omitting `MacroBody` (`RustParser.bnf:1503`) and `MacroArgument` (`RustParser.bnf:1594`) which both have `extraRoot = true`.

**Specific fix**:
1. Make `F04` depend on `F05` (so `AstNode`, `support`, and `PsiBuilder` signatures are concrete before codegen is written) AND include `rover-syntax/src/generated/` in `F04`'s compile verification (or split into `F04a-grammar-gen-ast` depending on `F05` + `F04b-grammar-gen-parser` with `F07` allowed to fix parser codegen bugs in `rover-grammar-gen`).
2. Add a `--out-parser-only` mode (make `--out-ast` optional in `rover-grammar-gen`) so `F07` never touches `src/generated/` outside its scope.
3. Explicitly include all `extraRoot` rules (`File`, `MacroBody`, `MacroArgument`, and all 6 `*CodeFragmentElement` rules).

---

### P0.4 `RoverDb` concurrency, cancellation, and macro-overlay model will deadlock and corrupt state under `resolve2` / `MacroExpansionManager`

**Evidence**:
1. **3-thread writer-starvation deadlock (`parking_lot::RwLock`)**: `ARCHITECTURE.md` §3.7 guards mutations with a `parking_lot::RwLock<()>` where readers hold a `DbSnapshot` read guard on a `rayon` pool and writers call `apply_change()`. In `intellij-rust`, `DefMapUpdater` (`FacadeUpdateDefMap.kt:129`) and `DefCollector::expandMacrosInParallel` (`DefCollector.kt:392–405`) spawn parallel worker tasks while holding a read action, and each subtask acquires a read action. Because `parking_lot::RwLock` is **writer-preferring**, if Worker 1 holds a read guard and blocks waiting on Rayon subtask Worker 2 to acquire `db.snapshot()`, and LSP `didChange` calls `write()` in between, `parking_lot::RwLock` blocks Worker 2 behind the writer while the writer waits for Worker 1 — a deterministic 3-thread deadlock.
2. **Macro expansion write-during-read inversion**: `ARCHITECTURE.md` §3.6–3.7 says `MacroExpansionOverlay` adds virtual `FileId`s into `Vfs` and indexes them into `StubIndex`. In `intellij-rust`, `DefCollector` expands macros into `MacroExpansionSharedCache` during read-locked `DefMap` building, and a separate background `MacroExpansionTask` (`MacroExpansionTask.kt:65–116`) flushes virtual files into VFS + StubIndex inside a write action (and `updateInUnitTestMode()` flushes synchronously in tests). `ARCHITECTURE.md` does not separate the read-phase expansion cache (`MacroExpansionSharedCache`) from the write-phase VFS/StubIndex flush (`MacroExpansionTask`), nor explain how `DefMap` / `MacroExpansionManager` avoids calling `apply_change()` from inside a `DbSnapshot`.
3. **Unwind cancellation corrupts non-poisoning locks & in-place `DefMapService` state**: `ARCHITECTURE.md` §3.7 unwinds cancellation via `std::panic::resume_unwind(Box::new(Cancelled))`. `DefMapService` mutates `DefMapHolder` (`changedFiles`, `shouldRebuild`, `defMap`) in-place under `defMapsBuildLock` (`DefMapService.kt:48–139`), and `parking_lot::Mutex` does **not** poison on unwind. If `check_canceled_current()` unwinds mid-update of `DefMapHolder`, `changedFiles` or `fileIdToCrateId` can be left half-mutated with no poisoning error. Furthermore, `rayon` propagates panics out of `join`/`par_iter` and panics on `Drop` if unhandled; `recursion_guard` thread-local stacks and `CancellableOnceLock` must use RAII drop guards so unwinding cleans them up cleanly.
4. **Missing function-body vs structural change detection (`rust_structure_rev`)**: In IntelliJ, `RsPsiManagerImpl.updateModificationCount` (`RsPsiManager.kt:187–224`) relies on fine-grained `PsiTreeChangeEvent` to avoid bumping `rustStructureModificationTracker` for edits inside function bodies (except nested items and macro calls/whitespace inside macros). In Rover, edits arrive as raw `TextEdit` ranges on immutable green trees in `rover-db` (which cannot depend on `rover-core`). Neither `ARCHITECTURE.md` nor `F10` defines how `apply_change` decides whether to bump `rust_structure_rev`. Bumping it on every edit destroys incremental caching (every keystroke invalidates all `DefMap`s, `ImplLookup`, and type inference); never bumping it causes stale resolution.

**Specific fix**:
1. **Snapshot propagation, never re-locking**: Subtasks spawned from a read query must borrow `&DbSnapshot` (using `rayon::scope` so no child thread re-acquires `RwLock::read()`), OR use `parking_lot::RwLock::read_recursive()` strictly for scoped child workers while ensuring cancellation wakes waiting tasks before `write()` blocks them. Better yet, replace the global `RwLock` around reads with an **epoch + atomic reader count / copy-on-write snapshot** (or pass `&DbSnapshot` through `rayon::scope` and forbid `db.snapshot()` inside worker threads with a debug assertion).
2. **Explicit two-phase macro pipeline**: Document and implement `MacroExpansionSharedCache` (lock-free `DashMap<HashCode, Arc<ExpansionResult>>` populated during read-locked `DefMap` construction with zero `Vfs`/`StubIndex` mutation) plus `MacroExpansionTask::flush_to_db(db)` (which calls `db.apply_change` outside any read snapshot to update `MacroExpansionOverlay` + `StubIndex`).
3. **Transactional `DefMap` builds**: Build the new `CrateDefMap` into a local value and commit to `DefMapHolder` atomically in one non-cancellable step (clearing `changedFiles` only after commit, never before); require RAII guards for `recursion_guard` and `with_cancellation_token`.
4. **Structural diff hook in `rover-db`**: Register a `StructureChangeClassifier` callback (implemented in `rover-core::psi::rs_psi_manager`) invoked by `RoverDb::apply_change(file_id, old_tree, new_tree, edits)` that checks whether every edited byte range stays strictly inside a `BLOCK` owned by a function/closure/const-body without touching any item, macro call, or macro definition (or compares old vs new `StubTree` plus macro-call token ranges).

---

### P0.5 Oversized foundation tasks (>2.5h) and broken phase dependencies (`F09`, `F11`, `F14`, `F15`)

**Evidence**:
- **`F09-cargo-model-and-toolchain` (150 min)**: Asks a single agent to port **all 57 Kotlin files (8,338 LOC)** of `rover-cargo` (`CargoConfig`, `CfgOptions`, `CargoWorkspace`, `FeatureGraph`, `StandardLibrary`, `CargoMetadata`, `RsToolchain` + 6 flavors, `Cargo`/`Rustc`/`Rustup`/`Rustfmt`, 5 settings services, `CargoProjectsServiceImpl`, `TestCargoProjectsServiceImpl`, `CargoSyncTask`, `CargoArgsParser`, `RsAnsiEscapeDecoder`, PLUS new `manifest_edit.rs` + unit tests). That is ~3x–4x larger than a 2.5h task.
- **`F11-core-psi-stubs-foundation` (150 min)**: Asks a single agent to design and implement `PsiNode<N>`, 5 polymorphic `AnyRs*` enums, `RsFile` (387 LOC), `RsPsiManager` (289 LOC), `RsPsiFactory` (651 LOC), `RsCodeFragment` (186 LOC), `RsElement` (308 LOC), `completion_utils`, PLUS the entire stub layer (`StubImplementations.kt` is 2,249 LOC + `StubInterfaces.kt` 237 LOC + `StubIndexing.kt` 107 LOC + `BlockMayHaveStubsHeuristic`) = **~4,500+ LOC** of foundational code.
- **`F04-grammar-generator` (150 min)**: Building a Grammar-Kit BNF parser + Expression-priority Pratt rewriter (`extends(".*Expr") = Expr` with 30+ precedence levels, `rightAssociative`, 150 `pin`/`recoverWhile`/`upper`/`left`/`fake`/`meta` annotations) + AST + parser + stub codegen in one shot is a major compiler-frontend task.
- **`F14-test-harness` and `F15-lsp-server-skeleton` run before their dependencies exist**: `phases.json` runs `F14` and `F15` concurrently with Skeletons (before Body phase). Yet `F14` item 3 requires `"wiring TestCargoProjectsServiceImpl + CrateGraphService + MacroExpansionManager into a fresh RoverDb per test"` — neither `CrateGraphService` nor `MacroExpansionManager` nor `DefMapService` nor type inference exists until AFTER the Body phase! Similarly, `F15` can only write stub handlers, and **no task in `phases.json` exists to wire real `rover-core`/`rover-ide`/`rover-toml` engines into `F14` and `F15` after Body phase**.

**Specific fix**:
1. Split `F09` into 3 tasks: `F09a-cargo-workspace-cfg-metadata` (workspace, cfg, features, metadata, stdlib, `manifest_edit`), `F09b-cargo-toolchain-and-tools` (toolchain, flavors, `Cargo`/`Rustc`/`Rustup`/`Rustfmt`, `util`), `F09c-cargo-projects-service` (`CargoProjectsService`, `TestCargoProjectsServiceImpl`, settings, `CargoSyncTask`).
2. Split `F11` into 2 tasks: `F11a-core-psi-handles-and-factory` (`PsiNode<N>`, `AnyRs*`, `RsFile`, `RsPsiManager`, `RsPsiFactory`, `RsCodeFragment`, `completion_utils`) and `F11b-core-stubs-and-indices` (stub types, `RsStubBuilder`, `BlockMayHaveStubsHeuristic`, 8 stub indices + `RsAliasIndex`).
3. Split `F14` into `F14a-test-harness-core` (pre-test-port: markers, `FileTree`, `TestConfig`, `TestWrapping`, `AstLoadGuard`, base harness traits) and `F14b-test-harness-wiring` (post-Body: wire `CrateGraphService`, `DefMapService`, `MacroExpansionManager`, `RsInferenceContext`, `rover-ide`, `rover-toml` into concrete `*TestBase` drivers). Add an explicit post-Body task `F15b-lsp-handler-wiring` to connect `rover-lsp/src/handlers.rs` to real `rover-ide`/`rover-toml` passes.

---

## P1 — Major Architectural, Determinism, and Planning Defects

### P1.1 `CONVENTIONS.md` has fatal naming & signature ambiguities for parallel agents

**Evidence**:
1. **Zero rules for Kotlin default parameters (269 functions) and overloading (527 same-file same-name functions)** across `~/src/intellij-rust/src/main/kotlin/org/rust/`. Rust has neither. Two agents porting caller and callee in parallel will invent incompatible signatures (e.g., `foo(db, x)` vs `foo(db, x, false, None)` vs `foo_with_options(...)`).
2. **Multiple choices for keyword collisions** (`CONVENTIONS.md` §2.10):
   - `type` → "`ty` or `kind` / `type_`"
   - `mod` → "`mod_` or `module`"
   - `ref` → "`ref_` or `reference`"
   - `fn` → "`func` / `fn_`"
   Two agents will pick different identifiers (`module` vs `mod_`, `ty` vs `type_`).
3. **Multiple choices for `object`, extension functions, and `sealed class`**:
   - §2.3: `object Foo` → "`pub struct Foo;` OR `pub mod foo`"
   - §2.4: extension functions → "`<FileStem>Ext` OR inherent `impl` OR `<ModuleOrFeature>Ext` OR free function"
   - §2.7: `sealed class` with shared fields → "wrapper struct OR accessor methods on enum"
   - `ARCHITECTURE.md` / `F10` vs `CONVENTIONS.md`: `F10` aliases `Arc<RoverDb>` as `Project`, while `CONVENTIONS.md` §2.2 mandates `db: &RoverDb`.
4. **Glob re-exports (`pub use self::<file>::*;`) collide in 10 real modules**: Static analysis of `inventory.json` shows 10 same-module top-level symbol collisions that will fail to compile under `CONVENTIONS.md` §1.2's mandatory wildcard re-export rule:
   - `rover-cargo::project::settings`: `SERVICE_NAME` (3 files)
   - `rover-core::macros`: `MacroExpander` (`MacroExpander.kt` & `MacroExpansion.kt`)
   - `rover-core::utils::evaluation`: `ConstExpr` (`ConstExpr.kt` & `ConstExprEvaluator.kt`)
   - `rover-core::psi::ext`: `QueryAttributes` (4 files)
   - Plus duplicate helper constants/extensions (`LOG`, `MOCK`, `Context`, `getContext`, `ErrorCode`) across several modules.
5. **Ambiguous single-file vs directory mapping rules**: `CONVENTIONS.md` §1.1 says to append `<snake_case_file>.rs` under `module`, and §1.2 refers to JSON keys `(target_crate, target_module)` (actual keys in `mapping_rules.json` are `crate` and `module`). Yet 10 target modules have multiple single-file rules pointing to the same `module` (`rover-core::import` [4 files], `rover-ide::runconfig::test` [4 files], `rover-ide::actions` [3 files], `rover-syntax::doc_syntax` [7 files], `rover-syntax::literal` [4 files], `rover-syntax::escapes` [3 files], `rover-syntax::token_type` [2 files], `rover-base::constants` [3 files], `rover-base::task_queue` [2 files], `rover-base::settings` [2 files]). Foundation tasks merge some into `<module>.rs` (e.g., `F03` puts both task-queue files in `task_queue.rs`) while splitting others into `<module>/<file>.rs`.
6. **No pre-pinned core types before Skeleton fan-out**: `Ty`, `Const`, `Region`, `Substitution`, `BoundElement<T>`, `ScopeEntry`, `CrateDefMap`, `ModData`, `RsDiagnostic`, and `FixDescriptor` are imported by hundreds of files across `rover-core` and `rover-ide`. Letting Skeleton agents invent them in parallel guarantees massive cross-package churn.

**Specific fix**:
1. Eliminate every "OR" choice in `CONVENTIONS.md`:
   - Keyword collisions: **strict 1-to-1 rule** — always append `_` (`type_`, `mod_`, `ref_`, `fn_`, `impl_`, `crate_`, `match_`, `move_`, `in_`, `self_`), with zero ad-hoc synonyms.
   - Default parameters: Always keep the **full parameter list** on the canonical function (`fn foo(db: &RoverDb, a: A, b: bool, c: Option<C>)`); only add a `_default` convenience wrapper if called >10 times and explicitly declared in the Skeleton.
   - Overloading: Disambiguate deterministically by suffixing the differing parameter's type name in snake_case (e.g., `resolve_path`, `resolve_type_ref`), or use a trait when dispatched over a closed set of receiver types.
   - `object Foo`: Always `pub struct Foo;` with inherent `impl Foo`.
   - Extensions: Always `<FileStem>Ext` trait for receiver-type extensions (never mix inherent vs trait vs free function).
   - Database parameter: Always `db: &RoverDb` (remove `type Project = Arc<RoverDb>` from `F10` to avoid split conventions).
   - Wildcard re-exports: Only re-export `pub` API items; keep `SERVICE_NAME`, `LOG`, `MOCK` private (`pub(crate)` or file-private) and require explicit `pub use` lists when two files share a name.
   - Single-file rules: Specify `"file": "<relative.rs>"` (or always place each `.kt` file at `<module>/<snake_case_stem>.rs` unless `"inline": true`). Fix `target_crate`/`target_module` typo in `CONVENTIONS.md` §1.2.
2. Add a small pre-Skeleton task (`F11c-core-domain-types`) that pins the exact Rust definitions of `Ty`, `Const`, `Region`, `Substitution`, `BoundElement`, `ScopeEntry`, `RsDiagnostic`, and `FixDescriptor` before parallel Skeleton agents start.

---

### P1.2 Missing cross-layer seams, broken `drop`/`defer-ui` boundaries, and omitted runtime resources

**Evidence**:
1. **Undocumented upward dependency in `RsDiagnostic.kt`**: `src/main/kotlin/org/rust/lang/utils/RsDiagnostic.kt:38,2341` (`rover-core`) calls `RsImportHelper.getTypeReferencesInfoFromTys` which is mapped to `rover-ide::utils::import::rs_import_helper`. `ARCHITECTURE.md` §3.9 did not catch this (it only promoted 4 of the files in `ide/utils/import/`, leaving `RsImportHelper.kt` in `rover-ide`).
2. **Broken `drop` / `defer-ui` boundaries (41 dropped/deferred files imported by ported main files; 14 by ported tests)**:
   - **`defer-ui` files define headless interfaces & data models needed by ported code and tests**:
     - `RsMemberSelectionPanel.kt` (`defer-ui`) defines `RsMemberInfo` imported by ported `RsExtractTraitHandler.kt`.
     - `extractFunction/ui.kt`, `extractStructFields/ui.kt`, `generate/ui.kt`, `implementMembers/ui.kt`, `introduceConstant/ui.kt`, `introduceParameter/ui.kt`, `extraxtExpressionUi.kt`, `inlineUtils.kt` (`defer-ui`) define the headless `*Ui` traits and `MOCK` test hooks imported directly by ported refactoring handlers AND ported tests (`RsExtractFunctionTest`, `RsIntroduceConstantTest`, `RsExtractStructFieldsTest`, `RsChangeSignatureTest`).
     - `RsShowMacroExpansionActions.kt` (`defer-ui`) defines `RsShowMacroExpansionActionBase` imported by ported `RsShowMacroExpansionIntentions.kt`.
   - **Ported code & tests depend on dropped `runconfig` and `actions` files**:
     - `CargoTestRunConfigurationProducerBase.kt` and `CargoExecutableRunConfigurationProducer.kt` (ported to `rover-ide::runconfig`) inherit from `CargoRunConfigurationProducer` and use `CargoCommandConfiguration` / `mergeWithDefault` — all **dropped** under `src/main/kotlin/org/rust/cargo/runconfig/`. Likewise `RunConfigurationProducerTestBase.kt` and 3 producer tests are ported while their base types are dropped.
     - `ShareInPlaygroundIntention.kt` (ported) delegates to dropped `ShareInPlaygroundAction.kt`.
     - `CargoProjectGenerationTest.kt` (ported) imports dropped `RsProjectTemplate` / `ide/newProject/Utils.kt`.
     - `RsEnterHandler.kt` (dropped under `ide/actions/`) is tested by ported `RsEnterInLineCommentHandlerTest.kt:206,218`.
     - `CargoSyncTask.kt` and `Rustup.kt` (ported) import `DownloadResult` from dropped `cargo/util/InstallUtils.kt`.
     - `RustParserDefinition.kt` (`rover-syntax`) imports `RsDocLinkDestination` (`rover-core::doc::psi`), and `RsDocCommentElementType.kt` (`rover-syntax`) imports `RsDocCommentImpl`/`RsDocGapImpl` (`rover-core::doc::psi::impl_`) — both need explicit decoupling in §3.9 so `rover-syntax` stays acyclic.
3. **Missing runtime resource files**: `F03` only copies `RsBundle.properties` and `RsTomlBundle.properties`. It completely omits:
   - `~/src/intellij-rust/src/main/resources/compiler-info/builtin-attributes.json` (25 KB) and `compiler-features.json` (27 KB) — required at runtime by `CompilerFeature.kt` and `BuiltinAttributes.kt`!
   - `~/src/intellij-rust/src/main/resources/postfixTemplates/` (26 templates), `org/rust/ide/` (live templates), and `META-INF/{rust-core.xml,rust-toml.xml}` (canonical registration order for 78 inspections, 76 intentions, 14 annotators, 5 line marker providers, 3 inlay providers).
4. **Missing workspace dependencies in `F01`**:
   - `pulldown-cmark` (in Zed's `Cargo.lock`) — required by `F06` (`RsDocCommentElementType.kt` uses `org.intellij.markdown` CommonMark parser; 16 imports across the repo) and `rover-ide::docs`.
   - `unicode-ident` (in Zed's `Cargo.lock`) — required by `F06` (`RustLexer.flex:112` uses `[\p{xidstart}][\p{xidcontinue}]*`).
   - Git index reader for `rover-toml::crates::local` (`CratesLocalIndexServiceImpl.kt` has 15 `org.eclipse.jgit` imports) — neither `gix`/`git2` nor a `git` CLI / sparse-index strategy is specified, and neither `gix` nor `git2` is in Zed's `Cargo.lock`.
   - `lsp-server` is listed in `F01` but is **not** in Zed's `Cargo.lock` (verify crates.io/offline vendor availability or reuse Zed's `lsp` / lightweight JSON-RPC framing).

**Specific fix**:
1. Promote `getTypeReferencesInfoFromTys` (from `RsImportHelper.kt`) into `rover-core::import`, and document the `RsDocCommentElementType` / `RustParserDefinition` pure-syntax decoupling in `ARCHITECTURE.md` §3.9.
2. For all `defer-ui` refactoring files, explicitly extract their pure data models (`RsMemberInfo`) and headless `*Ui` traits into `rover-ide::framework::refactoring` (in `F13`), leaving only the Swing dialog classes in `defer-ui`.
3. Define a minimal headless `CargoRunConfig` / `CargoRunConfigurationProducer` trait in `rover-ide::runconfig` (or drop `runconfig/producers` tests alongside `runconfig/`), drop `ShareInPlaygroundIntention.kt` and `CargoProjectGenerationTest.kt` (their targets are dropped), keep `RsEnterHandler.kt` (39 LOC) in `rover-ide::typing`, and move `DownloadResult` into `rover-cargo::util`.
4. Add `compiler-info/{builtin-attributes,compiler-features}.json` (and live/postfix template metadata) to `F03`/`F11` resources, and add `pulldown-cmark` + `unicode-ident` + a `git`/sparse-index plan to `F01`.

---

### P1.3 `TreeOrigin`, `CacheKey`, and `PsiEditor` designs have concrete semantic holes

**Evidence**:
1. **`TreeOrigin::CodeFragment` is missing its context PSI element**: `ARCHITECTURE.md` §3.1 defines `TreeOrigin::CodeFragment { context_file, kind }`. In `RsCodeFragment.kt:33`, `context` is a specific `RsElement` (e.g., an expression inside a block or inner `mod`), NOT the file root — name resolution inside completion/refactoring fragments must walk up from `context` to see local variables, type params, and inner imports. Likewise `TreeOrigin::Doctest` lacks host `(FileId, TextRange)`, and in-memory `MacroExpansion` (`EXPR`/`PAT`/`TYPE`/`STMT`) has no VFS `FileId`.
2. **`CacheKey` in `CONVENTIONS.md` Example 3 omits `FileId`/`TreeId`**: `CacheKey::new(CacheNs::TypeInference, owner.ptr())` keys only by `(RawSyntaxKind, TextRange)`. Two files with a function at the same byte range will **collide in `RoverDb`'s global cache** and return the wrong file's `RsInferenceResult`!
3. **In-place PSI mutations (449 call sites across 174 files in `ide/`)**: `ARCHITECTURE.md` §3.8 reduces mutations to `TextEdit` ranges + `commit_to_db(db)`, with no worked example in `CONVENTIONS.md`. In `intellij-rust`, intentions/fixes/refactorings routinely perform chained mutations on the same subtree (`el.replace(newEl)` → `addAfter(comma, newEl)` → `reformat(newEl)` → `RsImportHelper.importTypeReferencesFromTy(context, ty)`). Recording overlapping/nested byte-range edits panics `TextEditBuilder`; calling `commit_to_db` invalidates all previously held `SyntaxNode`s and `SyntaxNodePtr`s.

**Specific fix**:
1. Change `TreeOrigin` to:
   - `Physical(FileId)`
   - `MacroExpansion { tree_id: TreeId, file_id: Option<FileId>, call: SyntaxNodeId }`
   - `CodeFragment { tree_id: TreeId, context_tree: TreeOriginId, context_ptr: SyntaxNodePtr, kind: CodeFragmentKind }`
   - `Doctest { tree_id: TreeId, host_file: FileId, host_range: TextRange }`
   - `Synthetic { tree_id: TreeId }`
2. Define `NodeKey = (TreeId, SyntaxNodePtr)` (where `Physical(file_id)` maps deterministically to `TreeId`) and require every `CacheKey` in `RoverDb` to embed `NodeKey` (or `FileId`).
3. Define a concrete `PsiEditor` protocol + worked example in `CONVENTIONS.md` §5: either (a) a mutable green-tree rewriter (`SyntaxEditor` modeled on `rust-analyzer`'s `syntax::syntax_editor::SyntaxEditor`, supporting `replace`, `delete`, `insert_after`, `insert_before` on nested nodes and emitting a single unified `TextEdit` + optional `reformat`), or (b) explicit multi-phase `PsiTransaction` rules forbidding nested edits before `commit_to_db` and re-resolving anchors by path/offset after commit. (`SyntaxEditor` on green trees is ~300 LOC and eliminates an entire class of overlapping-range bugs across 174 files.)

---

### P1.4 Memory and performance choices that will require rewrites later

**Evidence**:
1. **Un-interned recursive `Ty` enum**: Neither `ARCHITECTURE.md` nor `CONVENTIONS.md` specifies interning or `Arc`-wrapping `Ty` (`TyAdt`, `TyTuple`, `TyFunction`, `TyReference`, etc.). Following `CONVENTIONS.md` §2.7 literally makes `Ty` a recursive enum with `Vec<Ty>`/`Box<Ty>`, turning every type fold, substitution, unification probe, and `ObligationForest` cache lookup into $O(\text{tree size})$ deep clones and hashes.
2. **Nested `DashMap` inside `DashMap` for `StubIndex`**: `ARCHITECTURE.md` §3.3 specifies `(IndexId, IndexKey) -> DashMap<FileId, SmallVec<[IndexValue; 2]>>`. Each `DashMap` allocates 16–64 internal `RwLock<HashMap>` shards (~2–8 KB minimum even with 1 entry!). Across stdlib + a medium Cargo workspace (~100k–300k distinct symbol/impl keys), a `DashMap` per key wastes **hundreds of megabytes to gigabytes of RAM**.
3. **Unbounded stale keys in `RoverDb`'s global cache**: Keying `CachedValue` by `(CacheNs, FileId, TextRange)` in one global `DashMap` leaves orphaned entries for every edited `TextRange` and every ephemeral `CodeFragment`/`Synthetic` tree until LRU eviction.
4. **Owned `Vec<RsFoo>` from generated AST accessors**: `F04` specifies `fn expr_list(&self) -> Vec<RsExpr>` on generated nodes instead of zero-allocation `AstChildren<RsExpr>` iterators, causing heap allocations on every AST traversal.
5. **Fresh stdlib indexing in every test**: `F14` creates `"a fresh RoverDb per test"`, while `@ProjectDescriptor` (mostly `WithStdlib*`) appears **568 times** across tests. Parsing and stub-indexing the entire Rust `core`/`alloc`/`std` source tree 568 times will make `cargo test` take tens of minutes or hours.

**Specific fix**:
1. Represent `Ty` as `pub struct Ty(Arc<TyData>)` (or interned via `triomphe::Arc` with precomputed `TypeFlags` and cached `u64` hash in `TyData`), making `Clone` $O(1)$ and `Eq`/`Hash` fast-path.
2. Replace the inner `DashMap` in `StubIndex` with `DashMap<(IndexId, IndexKey), SmallVec<[(FileId, SmallVec<[IndexValue; 2]>); 4]>>` (or a `RwLock<FxHashMap<FileId, ...>>` only when an entry exceeds 8 files), cutting per-key overhead from ~4 KB to ~48 bytes.
3. Partition per-file caches by `FileId` (`DashMap<FileId, FileCaches>`) so file edits or `CodeFragment` drops discard stale entries in $O(1)$ without leaking.
4. Emit `AstChildren<N>` iterators from `rover-grammar-gen` (with `.collect::<Vec<_>>()` only where callers need indexing).
5. Build a process-global `LazyLock<Arc<PrebuiltStdlib>>` in `rover-test-harness` that parses and stub-indexes stdlib **once per test binary** and mounts it read-only into each test's `RoverDb` in <1 ms.

---

## P2 — Test Harness, Mapping Coverage, and Zed Integration Gaps

### P2.1 Test harness ignores 638 external golden fixtures AND the pre-extracted 11,576-test JSON corpus

**Evidence**:
1. **638 external test fixture files in `~/src/intellij-rust/src/test/resources/`** are completely unmentioned in `ARCHITECTURE.md`, `CONVENTIONS.md`, and `F14`:
   - 226 MIR golden files (`lang/core/mir`)
   - 185 Parser golden `.rs` + `.txt` PSI tree dumps (`lang/core/parser/fixtures/{complete,partial}`)
   - 58 Lexer golden `.rs` + `.txt` token dumps (`lang/core/lexer`)
   - 58 Cargo runconfig producer fixtures, 38 Formatter fixtures, 30 Folding fixtures, 28 Move refactoring fixtures, 6 Line comment typing fixtures, 5 Stub golden tree dumps, 3 Annotator fixtures.
   - `203` tests across `12` test classes call zero-arg `doTest()` loading external files by test method name! `F14` has no PSI-tree-to-IntelliJ-`.txt` serializer, no lexer dump serializer, no MIR dump comparator, and no plan for locating/copying `src/test/resources/` or `testData/test-proc-macros/`.
2. **Pre-extracted `rover/testdata/intellij/` JSON corpus is completely ignored**: `rover/testdata/intellij/INDEX.md` already contains **11,576 extracted test methods** from 694 Kotlin files, **91.7% (10,619) fully literal**! Instead of using a data-driven Rust test runner (or mechanical generator) over `rover/testdata/intellij/`, `CONVENTIONS.md` §6 asks agents to hand-port **163,205 LOC** of Kotlin test files into Rust raw strings — huge token cost and transcription error risk.
3. **Missing test annotations & descriptors**:
   - Missing from `CONVENTIONS.md` / `F14`: `@MockRustcVersion` (**183** uses), `@SkipTestWrapping` (**81** uses), `@MinRustcVersion` / `@MaxRustcVersion` (**34** uses), `@WithDumbMode` (**28** uses — `RoverDb` has no dumb-mode flag!), `@WithoutExperimentalFeatures` (12), `@WithExcludedPath` (10), `@BothEditions`, `@CheckTestmarkNotHit`, `@ExpandMacros`.
   - `RustProjectDescriptors.kt` has **12** descriptor variants (`WithActualStdlib*`, `WithStdlibAndDependency*`, `WithStdlibWithSymlink*`, `WithProcMacroAndDependency*`, `WithProcMacroAndStdlib*`, `StdlibLike*`, etc.); `F14` only lists 5 and gives no build/caching strategy for `~/src/intellij-rust/testData/test-proc-macros`.
   - `intellij-rust` has **55** `*TestBase` subclasses; `F14` lists 14 and omits high-volume bases like `RsTypingTestBase` (107 uses), `RsInlineTestBase` (126 uses), `RsMoveTopLevelItemsTestBase` (105 uses), `RsSurrounderTestBase`, `RsJoinLinesHandlerTestBase`, `RsStatementUpDownMoverTestBase`, `RsLineMarkerProviderTestBase`, `MirBuildTest` (110 uses).

**Specific fix**:
1. Add a **data-driven JSON fixture runner** in `rover-test-harness` for the 91.7% fully literal tests in `rover/testdata/intellij/`, reserving hand-porting for the remaining ~8.3% non-literal tests and custom test bases.
2. Add external fixture support to `F14`: golden serializers matching IntelliJ's PSI tree `.txt` / lexer `.txt` / stub `.txt` / MIR dump formats, pointing at `~/src/intellij-rust/src/test/resources/` (or copied into `rover/testdata/resources/`), plus pre-building `testData/test-proc-macros` once per test binary for `WithProcMacros` descriptors.
3. Add `set_dumb_mode(bool)` to `RoverDb` (returning `IndexNotReady` / empty index results when enabled) so the 28 `@WithDumbMode` tests work faithfully, and add all missing `TestConfig` builder methods (`mock_rustc_version`, `min_rustc_version`, `skip_test_wrapping`, `without_experimental_feature`, `with_excluded_path`, `expand_macros`, `check_testmark_not_hit`).

---

### P2.2 Zed integration (`ARCHITECTURE.md` §6) mismatches Zed's actual LSP & remote architecture

**Evidence**:
1. **Remote SSH/WSL/Docker proxying claim is false for `rover/*` custom methods**: `ARCHITECTURE.md` §6 states *"Works seamlessly with Zed's existing remote development (SSH/WSL/Docker) because Zed already proxies LSP servers over remote connections."* In reality, Zed's `crates/project/src/lsp_store/lsp_ext_command.rs` and `crates/project/src/lsp_store/rust_analyzer_ext.rs:109–118` show that **every custom LSP request/notification requires explicit `rpc::proto` message definitions (`crates/proto`), `LspCommand` trait impls, and `LocalLspStore`/`RemoteLspStore` handlers**. Adding 10 custom `rover/*` requests without a generic `proto::LspCustomRequest` proxy (or per-method proto definitions) will break every `rover/*` feature over SSH/WSL remote dev.
2. **Duplicates Zed's existing `rust-analyzer` LSP extensions**: Zed already implements full editor UI + remote RPC for `rust-analyzer/expandMacro` (`ExpandMacro`), `experimental/parentModule` (`GoToParentModule`), `experimental/externalDocs` (`OpenDocs`), `experimental/runnables` (`Runnables`), and `rust-analyzer/{run,cancel,clear}Flycheck`. `ARCHITECTURE.md` §6 invents incompatible `rover/expandMacro`, `rover/gotoSuper`, `rover/externalLinter/run`, and forgets to update `crates/editor/src/rust_analyzer_ext.rs:34` (which hardcodes `status.name == RUST_ANALYZER_NAME`).
3. **`Cargo.toml` (`rover-toml`) is never wired into Zed**: `ARCHITECTURE.md` §6 only registers `RoverLspAdapter` in `crates/languages/src/rust.rs`. There is no TOML language server registration, so `rover-toml` (57 files, 4,605 LOC) will never receive `Cargo.toml` buffers in Zed.
4. **Both `rover` and `rust-analyzer` will launch simultaneously**: `crates/languages/src/lib.rs:166–172` starts all registered adapters unless disabled in `assets/settings/default.json` (`"Rust": { "language_servers": ["rover", "!rust-analyzer", "..."] }`). This setting is missing from §6.
5. **No `rover-lsp` binary packaging/discovery or `semantic_token_rules` plan**: §6 says *"launching bundled/built `rover-lsp` binary"* with no `LspInstaller` lookup order (env var / sibling of `zed` binary / PATH / remote server deployment) and does not reconcile `crates/languages/src/rust.rs`'s `semantic_token_rules()` (currently tuned to `rust-analyzer` token modifiers) with `rover-lsp`'s `RsColor` semantic token legend.

**Specific fix**:
1. Support Zed's existing standard extension methods (`rust-analyzer/expandMacro`, `experimental/parentModule`, `experimental/externalDocs`, `experimental/runnables`, `rust-analyzer/{run,cancel,clear}Flycheck`, `experimental/serverStatus`) in `rover-lsp` alongside `rover/*` extensions, and generalize `crates/editor/src/rust_analyzer_ext.rs` + `crates/project/src/lsp_store/rust_analyzer_ext.rs` to match both `"rover"` and `"rust-analyzer"`.
2. Add a single generic `proto::LspExtCustomRequest { project_id, language_server_id, method, params_json }` in `crates/proto` + `LocalLspStore`/`RemoteLspStore` so all `rover/*` extensions automatically work over SSH/WSL/Docker remote development.
3. Register `RoverLspAdapter` for both `Rust` and `TOML` (filtering to `Cargo.toml` / `.cargo/config.toml` or matching workspace root), disable `rust-analyzer` by default in `assets/settings/default.json` (`"language_servers": ["rover", "!rust-analyzer", "..."]`), define the exact `rover-lsp` binary lookup/bundling path (including `remote_server`), and align `semantic_token_rules()` with `rover-lsp`'s token legend.

---

### P2.3 Weak or misleading verify commands in `foundation_tasks.json`

**Evidence**:
- `F04`: `cargo test -p rover-grammar-gen` never compiles generated Rust code against `rover-syntax`.
- `F08`: `cargo test -p rover-syntax toml` succeeds with **0 tests run** if test module/function names don't include `toml` (and `F07` similarly with `parser`).
- `F14` & `F15`: Verified only against empty stubs, with no post-Body verification task ensuring real engine integration passes.

**Specific fix**:
- Use exact test module paths (`cargo test -p rover-syntax toml_syntax::` and `parser::`) and require `-- --nocapture` or a non-zero test count check (or `cargo nextest` / `| grep -q 'test result: ok\. [1-9]'`) in foundation verify commands.
- Make `F04` compile its generated output against `rover-syntax` (see P0.3).

---

## P3 — Minor Inconsistencies & Hygiene

1. **JSON key mismatch in `CONVENTIONS.md` §1.2**: Refers to `(target_crate, target_module)` while `rover/plan/mapping_rules.json` uses `("crate", "module")`.
2. **`AGENTS.md` crate library path preference**: Root `AGENTS.md` states *"prefer specifying `[lib] path = "...rs"` instead of `lib.rs`"* while `F01` uses `src/lib.rs` for all crates. Clarify explicitly in `ARCHITECTURE.md` that `rover/` follows standard `src/lib.rs` (or update `F01` to use `src/<crate_name>.rs`).
3. **Count drift**: `ARCHITECTURE.md` §2/§7 says "~700 test files" and `crates.json` says "~702 test files"; `inventory.json` actually has **726** ported test files (`702` in `rover-tests` + `24` in `rover-test-harness`).
4. **Unused/empty schema file**: `~/src/intellij-rust/src/main/resources/jsonSchema/cargo.toml-schema.json` is 0 bytes (generated at Gradle build time in upstream `intellij-rust`); note in `rover-toml` mapping that `json_schema` needs either a bundled Cargo.toml JSON schema or a stubbed provider so agents don't fail looking for a populated schema file.

---

## Recommended Fix Order Before Launching Phase 1

1. **Fix `PsiNode<N>` identity + generated stub-or-AST child accessors** (`ARCHITECTURE.md` §3.1, `CONVENTIONS.md` §3, `F04`, `F11`) — *P0.1*.
2. **Fix `RoverDb` concurrency (`&DbSnapshot` scoping), two-phase `MacroExpansionSharedCache` → `MacroExpansionTask` flush, transactional `DefMap` commits, `StructureChangeClassifier` for `rust_structure_rev`, and `TreeOrigin`/`NodeKey`** (`ARCHITECTURE.md` §3.2–3.7, `F10`, `F12`) — *P0.4, P1.3*.
3. **Fix memory/perf primitives up front** (`Arc`-wrapped `Ty`, flat `StubIndex` inner storage, per-`FileId` cache partitioning, `AstChildren` iterators, shared `PrebuiltStdlib` in tests) — *P1.4*.
4. **Tighten `CONVENTIONS.md`** (single deterministic rule for keywords, default params, overloading, `object`, extensions, `PsiEditor`/`SyntaxEditor`, glob collisions, single-file rules) — *P1.1, P1.3*.
5. **Reconcile `mapping_rules.json` + `foundation_tasks.json` + `phases.json`**:
   - Mark foundation-owned files `"action": "foundation"` and align filenames (*P0.2*).
   - Sequence `F04` after `F05` and split oversized tasks (`F04`, `F09`, `F11`, `F14`, `F15` → post-Body wiring tasks `F14b`/`F15b`) (*P0.3, P0.5*).
   - Fix `RsImportHelper` / `defer-ui` / `runconfig` / `resources` / `F01` dependencies (`pulldown-cmark`, `unicode-ident`) (*P1.2*).
   - Add data-driven runner for `rover/testdata/intellij/` + 638 external resources + missing test annotations/dumb mode (*P2.1*).
   - Update `ARCHITECTURE.md` §6 for Zed remote proto proxy, existing `rust-analyzer` extensions, `TOML` registration, `default.json` override, and `rover-lsp` binary discovery (*P2.2*).

---

## Chief Architect Revision Response

All P0, P1, P2, and P3 findings were cross-checked against `~/src/intellij-rust`, `~/port/tools/{validate_plan,expand}.py`, `Cargo.lock`, and Zed `crates/`, and resolved in `ARCHITECTURE.md`, `CONVENTIONS.md`, and `rover/plan/{crates,mapping_rules,foundation_tasks,phases}.json`, with the following specific rejections/adaptations:

1. **P0.2 — Rejected adding `"action": "foundation"` to `mapping_rules.json`**: `~/port/tools/validate_plan.py` enforces `action in ("port", "drop", "defer-ui", "defer")`, and `~/port/tools/expand.py` (`ported_headers()`) already skips any Kotlin file claimed via `//! Ported from intellij-rust: <path>` headers in `rover/crates/**/*.rs`. Instead, all foundation tasks (`F02`–`F14`) now mandate accurate `//! Ported from intellij-rust:` headers and align their filenames with `CONVENTIONS.md` §1.1 / `expand.py`.
2. **P0.5 — Rejected placing post-Body `F14b`/`F15b` inside `foundation_tasks.json` and splitting `F04`**: `expand.py` emits all of `foundation_tasks.json` into `05-foundation` (phase `0-foundation`) and `validate_plan.py` forbids dependencies outside `foundation_tasks.json`. Instead, `F14`/`F15` use pluggable `TestEngineHooks` / handler hooks against Phase 0 crates, with post-Body wiring (`W-harness-wiring`, `W-lsp-wiring`) specified in `ARCHITECTURE.md` §7 and `phases.json` for Phase 3. `F09` (`F09a`/`F09b`/`F09c`) and `F11` (`F11a`/`F11b`/`F11c`) were split as recommended; `F04` was kept single-task (now depending on `F05`, with `F07` permitted to fix parser-codegen edge cases sequentially in `rover-grammar-gen/src`) to avoid unnecessary foundation churn.
3. **P1.2 — Rejected dropping `ShareInPlaygroundIntention.kt`, `CargoProjectGenerationTest.kt`, and `runconfig/producers` tests**: Per the project owner's requirement to preserve all non-UI RustRover features in Zed, we instead split `cargo/runconfig/`, `ide/actions/`, `cargo/util/`, `ide/newProject/`, `ide/console/`, and `ide/refactoring/*ui.kt` per file—porting all non-UI engine logic (runnables/command config, libtest & cargo JSON parsers, CLI completion, playground URL builder, crate creation/validation, doctest enter handler, console folding/REPL context, headless refactoring `*Ui` traits) and marking user-facing UI panels/banners as `defer-ui` rather than `drop`.

