# Rover Performance Profile and Optimization Plan

> **Status:** All of the planned optimizations, including `P01`–`P08`, landed after the
> Scoreboard v1 (2026-12-11) baseline: the whole `P01`–`P10` set from §4 is merged. The baseline
> numbers and hotspot analysis below describe the engine *before* those changes and are kept as a
> record of why each change was made. For current numbers, run `rover/tools/bench/scoreboard.sh`
> (or `--quick`). Results go to `rover/tools/bench/results/`.

Optimization plan for `rover-lsp` and the `rover/` engine to beat `rust-analyzer` across the head-to-head
scoreboard (`rover/tools/bench/scoreboard.sh`, Scoreboard v1 in `rover/docs/QA_REALWORLD.md` and
`rover/tools/bench/results/2026-12-11.md`) while preserving behaviour (97%+ of the ported intellij-rust
corpus passing, zero regressions on `noregress.py`).

## 1. Baseline Numbers (Scoreboard v1, 2026-12-11)

Measured on release `rover-lsp` (`36ba54b695`, glibc malloc defaults) vs `rust-analyzer 1.100.1` across
five real-world workspaces (`ripgrep`, `serde`, `tokio`, `clap`, `rustlings-sol`), idle 96-CPU host.
Aggregate scoreboard wins: **rover 16, rust-analyzer 28, ties 14**. Rover already wins almost every
quality metric (completion recall +6.8 pts, ranking +1.6/+2.8 pts, goto +5.1 pts, hover +3.5 pts,
references +2.7 pts, workspace symbol hit +8 pts, seeded errors +16 pts). Performance losses account
for 25 of the 28 losses (the remaining 3 are false errors and panics).

### Performance metrics where Rover loses (or wins narrowly)

| Metric (aggregate across 5 projects) | Rover | rust-analyzer | Ratio (R/RA) | Target after P01–P10 |
|---|---:|---:|---:|---:|
| Edit-to-diagnostics (1-char edit, large file) p50 / p95 / max | 3,092 / 3,607 / 3,685 ms | 31 / 107 / 109 ms | **99.7×** / 33.8× / 33.7× | ≤ 30 / 80 / 100 ms |
| Edit-to-diagnostics (seeded error) p50 / p95 / max | 667 / 3,460 / 5,596 ms | 21.8 / 129 / 246 ms | **30.6×** / 26.7× / 22.8× | ≤ 25 / 100 / 200 ms |
| Find references p50 / p95 / max | 1.2 / 21.6 / 5,368 ms | 1.0 / 12.6 / 176 ms | 1.2× / 1.7× / **30.5×** | ≤ 1.2 / 12 / 50 ms |
| Semantic tokens (full) p50 / p95 / max | 43.0 / 529 / 1,408 ms | 6.8 / 63.8 / 147 ms | **6.3× / 8.3× / 9.6×** | ≤ 6.0 / 55 / 130 ms |
| Document symbols p50 / p95 / max | 1.9 / 12.0 / 114 ms | 1.6 / 5.6 / 15.6 ms | 1.2× / **2.1× / 7.3×** | ≤ 1.5 / 5.0 / 12 ms |
| Completion p50 / p95 / max | 200 / 496 / 1,372 ms | 37.7 / 169 / 651 ms | **5.3× / 2.9× / 2.1×** | ≤ 35 / 150 / 500 ms |
| Request errors (cancelled completions) | 6 | 0 | +6 | 0 |
| Workspace symbol search p50 / p95 / max | 9.8 / 36.6 / 48.0 ms | 2.6 / 237 / 508 ms | **3.8×** / 0.15× / 0.09× | ≤ 2.0 / 10 / 15 ms |
| Steady-state RSS (after opening sampled files) | 3,768 MiB | 1,468 MiB | **2.57×** | ≤ 1,400 MiB |
| Peak RSS | 4,346 MiB | 1,983 MiB | **2.19×** | ≤ 1,850 MiB |
| Diagnostics of loaded project (startup) | 8.82 s | 3.63 s | **2.43×** | ≤ 3.5 s |
| CPU time until ready | 9.11 s | 6.40 s | **1.42×** | ≤ 5.5 s |
| Time to quiescent/ready | 3.79 s | 3.27 s | **1.16×** (clap 20.3 vs 3.4 s) | ≤ 2.5 s (clap ≤ 4.5 s) |
| Inlay hints (whole file) p50 / p95 / max | 6.5 / 46.4 / 83.4 ms | 3.9 / 33.1 / 89.1 ms | **1.67× / 1.40×** / 0.94× | ≤ 3.5 / 30 / 60 ms |

Narrow wins / ties to protect:
- Hover p50/p95/max (1.0 / 2.6 / 5.8 ms vs 1.1 / 1.9 / 107 ms)
- Go-to-definition p50/p95/max (0.9 / 1.1 / 2.4 ms vs 0.9 / 1.1 / 1.5 ms)
- Signature help p50/p95/max (0.8 / 1.0 / 1.1 ms vs 0.9 / 1.1 / 1.3 ms)
- RSS growth after 200 edits (+16 MiB vs +16 MiB)
- Ready time on `ripgrep` (1.69 vs 2.98 s), `serde` (2.44 vs 2.86 s), `rustlings-sol` (1.46 vs 2.70 s)

## 2. Profiling Method

1. **Profiling binary**: release build with frame pointers and line tables (no DWARF unwinding):
   ```bash
   cd rover && RUSTFLAGS="-C force-frame-pointers=yes" CARGO_PROFILE_RELEASE_DEBUG=line-tables-only \
       cargo build --release -p rover-lsp
   ```
2. **CPU profiling**: `sudo perf record -F 999 -g -p <pid>` (or `-F 499` wrapper for startup) attached to
   the running `rover-lsp` driven over the cached `/tmp/qa/bench-full/*.plan.json` plans, analyzed via
   `perf report --no-inline --children` and `--no-children`.
   - Captured 8 separate CPU profiles isolating every losing metric:
     1. `edit_diag` on `ripgrep` (`crates/core/flags/defs.rs`, 8,154 lines, 1-char edit inside string literal; reproduced 3,280–3,450 ms/edit)
     2. `semtok` on `serde` (`serde_core/src/de/impls.rs`, `serde_derive/src/de/identifier.rs`, `serde_derive/src/ser.rs`; reproduced 900–1,452 ms/call)
     3. `docsym` on `serde` (`serde_core/src/de/value.rs`, `impls.rs`, `private/de.rs`; reproduced 57–105 ms/call)
     4. `refs_tokio` on `tokio` (`run_fill_buf` `macro_rules!` at `tokio/tests/io_buf_reader.rs:24`; reproduced 5,955 ms cold / 553 ms warm vs RA 2.0 ms)
     5. `wsym` on `clap` (10 plan queries; reproduced 36–145 ms/call)
     6. `inlay` on `ripgrep` (`defs.rs`, `standard.rs`, `walk.rs`; reproduced 55–103 ms/call)
     7. `completion` on `serde` with **1 open file** (median 37.0 ms, beating RA's 66.1 ms!) vs **8 open files** (median 140.8 ms, 3.8× slower!)
     8. `startup` on `clap` (`ready=22.86 s`, `root_diag=29.63 s`, 70,845 samples across server + `cargo`/`rustc` children)
3. **Heap & RSS profiling**:
   - `heaptrack` wrapper on `ripgrep` (startup + DefMap + opening 3 files including `defs.rs`; 46.7M allocations, 1.97 GiB peak live heap, 2.50 GiB peak RSS), analyzed with `heaptrack_print` peak backtraces and folded peak flamegraph stacks.
   - Allocator arena test (`default glibc` vs `MALLOC_ARENA_MAX=2` vs `MALLOC_ARENA_MAX=4`) on `ripgrep` (35 files opened+closed) and `serde` (32 files).
4. **Focused benchmark suite**: added `rover/tools/bench/micro.py` with 9 subcommands (`edit-diag`,
   `semtok`, `docsym`, `wsym`, `refs`, `inlay`, `completion`, `startup`, `memory`) so each optimization
   task can measure its exact target in 15–60 s before verifying with `scoreboard.sh --quick`.

## 3. Hotspot Analysis (with Evidence)

### 3.1 Edit-to-Diagnostics (99.7× slower: 3,092 ms vs 31 ms)

**Profile (`perf_edit_diag.data`, ripgrep `crates/core/flags/defs.rs`, 3,280–3,450 ms/edit):**

| Inclusive % | Self % | Symbol / Subsystem |
|---:|---:|---|
| 99.01% | 0.01% | `rover_lsp::engine::diagnostics::annotations` |
| 69.29% | 3.85% | `inspect_tree` / `inspect_elements` (78 inspections in `ALL_INSPECTIONS`) |
| 29.08% | 0.63% | `annotate_tree` / `annotate_elements` (14 annotators in `ALL_ANNOTATORS`) |
| 16.88% | 8.97% | `PreorderWithTokens::next` (plus `child_element` 5.46% self, `drop_slow` 3.03% self, `new_child` 2.71% self, `drop_glue<WalkEvent>` 2.58% self) |
| 12.92% | 0.01% | `RsBorrowCheckerInspection` (`BorrowCheckContext::check` 5.95%, `ImplLookup::is_trait_implemented` 8.19%) |
| 11.27% | 2.18% | `RsFile::from_file_id` + `RoverDb::file_stub` (3.90% self) + `DashMap<FileId, Arc<FileData>>::_get` (5.73% self) |
| 10.36% | 0.11% | `evaluate_cfg_lazy_cfg_evaluator` → `LazyCfgEvaluator::create_evaluator` (7.84%) → `Arc<CfgEvaluator>::unwrap_or_clone` (7.16%) |
| 6.70% | 0.05% | `RsHighlightingAnnotator` (color-only, produces **zero** LSP diagnostics!) |
| 6.35% | 0.02% | `RsErrorAnnotator` |
| 6.19% | 0.01% | `RsLivenessInspection` |
| 5.32% | 0.08% | `RsCfgDisabledCodeAnnotator` (color-only!) |
| 2.86% | 0.02% | `RsHighlightingMutableAnnotator` (color-only!) |
| 1.20% | 0.22% | `RsDocHighlightingAnnotator` (color-only!) |

**Root causes:**
1. **Color-only annotators run during `publishDiagnostics`**: `rust_annotations` (`rover-lsp/src/engine/diagnostics.rs:124-156`) runs all 14 `ALL_ANNOTATORS` plus `RsMacroExpansionHighlightingPass`, even though `convert::diagnostic` discards `HighlightSeverity::TextAttributes`. Over ~17% of diagnostics CPU is spent computing colors that are immediately thrown away.
2. **92 separate full-tree walks per edit**: `rust_annotations` invokes `annotate_tree` 14 times and `inspect_tree` 78 times (`ALL_INSPECTIONS`), each independently running `root.descendants_with_tokens()` and `injected_files(db, root)` over the entire 8,154-line file. Pure red-tree traversal churn (`PreorderWithTokens`, `child_element`, `new_child`, `NodeData::drop_slow`, `inspect_elements`) consumes **~28% self / ~37% inclusive CPU**.
3. **No per-item incremental diagnostics caching**: `annotator_colors` (`rover-ide/src/framework/annotator.rs:1066-1143`) already caches per-top-level-item colors via `db.cached_relocatable(CHILD_COLORS, Deps::RUST_STRUCTURE | Deps::CARGO, ...)`, but `rust_annotations` has no equivalent. A 1-character edit inside one string literal re-runs all 78 inspections and all annotators over every single unchanged function in the file.
4. **Non-relocatable DFA/borrowck caches**: `self_inference_result` (`rover-core/src/types/extensions.rs:144`) uses `db.cached_relocatable`, so unchanged functions keep their inferred types across edits. However, `cached_for_owner` (`extensions.rs:260-269`) for `borrow_check_result`, `mir_borrow_check_result`, `control_flow_graph`, and `liveness` uses plain `db.cached`, dropping and recomputing borrowck (12.9%) and liveness (6.2%) for every function in the file on every edit.

### 3.2 Request Queueing, Completion Latency (5.3×), and Cancelled Completions (6 vs 0)

**Empirical comparison (`serde`, 15 positions):**
- With **1 open file**: completion median **37.0 ms** (already faster than rust-analyzer's `serde` p50 of 66.1 ms!).
- With **8 open files**: completion median jumps **3.8× to 140.8 ms** (and `open_scaling.py` on `ripgrep` shows hover-after-edit degrading **38 ms → 455 ms (8 open) → 1,699 ms (15 open)** vs RA's flat 22–23 ms).

**Profiles (`perf_comp_open1.data`, `perf_comp_open8.data`):**
- In `comp_open1`, **87.14%** of CPU is `update_diagnostics` and only **1.57%** is `rover_lsp::engine::completion::complete`.
- In `comp_open8`, **99.98%** of CPU across the 8 worker threads is `update_diagnostics`!
- **Top 2 self functions in `comp_open8` (24.2% total self CPU across 8 cores!)**:
  - **13.13% self**: `<BoundElement<PsiNode<RsTraitItem>> as Clone>::clone`
  - **11.08% self** (9.65% + 1.43%): `drop_glue::<BoundElement<PsiNode<RsTraitItem>>>`
  - **2.47% self**: `Substitution::new`

**Root causes:**
1. **Single FIFO worker queue + broadcast `update_diagnostics`**: `WorkerPool` (`rover-lsp/src/server.rs:368-396`) uses one unbounded FIFO channel for both interactive requests and background diagnostics. Both `did_open` (`server.rs:1229`) and `did_change` (`server.rs:1280`) call `update_diagnostics()`, queueing full-file diagnostics for *every open document* ahead of the next `completion` or `hover`.
2. **Spurious `process_changed_macros` cancelling completions**: `MacroExpansionManager::rust_psi_changed` (`rover-core/src/macros/macro_expansion_manager.rs:914-937`) triggers `process_changed_macros` on *every* `RustPsiChanged` event (even non-structural edits inside function bodies). When the background task flushes via `db.apply_change`, it cancels in-flight completions (`6 request errors vs 0`).
3. **Global atomic cache-line bouncing on `EMPTY_SUBSTITUTION`**: `EMPTY_SUBSTITUTION` (`rover-core/src/types/substitution.rs:36-41`) is a `LazyLock<Substitution>` holding 3 shared `Arc`s. Every `Substitution::empty()` clone and drop performs 3 atomic `fetch_add`/`fetch_sub` operations on the exact same 3 global cache lines across all 8 worker threads — causing **24.2% self CPU** under concurrency! Additionally, `BoundElement::with_subst` (`bound_element.rs:38-48`) heap-allocates a fresh empty `Arc<FxIndexMap>` for `assoc` on every call.

### 3.3 Semantic Tokens (6.3×–9.6×) and Inlay Hints (1.7×) — the `CfgEvaluator` Clone Bug

**Profile (`perf_semtok.data`, serde `impls.rs`/`identifier.rs`/`ser.rs`, 900–1,452 ms/call):**

| Inclusive % | Self % | Symbol |
|---:|---:|---|
| 90.63% | 0.73% | `RsMacroExpansionHighlightingPass::do_collect_information` |
| 59.30% | 0.65% | `AnyRsDocAndAttributeOwner::evaluate_cfg_lazy_cfg_evaluator` |
| 41.11% | 0.36% | `LazyCfgEvaluator::create_evaluator` |
| 36.93% | 0.19% | `Arc<CfgEvaluator>::unwrap_or_clone` |
| 29.62% | 1.73% | `RawTable<(String, HashSet<String>)>::clone` (+ 20.04% inner `RawTable<(String, ())>::clone` + 15.76% `String::clone` + 8.96% `Drop`) |
| 25.74% | 11.37% | `malloc` (+ 11.90% `cfree`) |
| 9.05% | 0.05% | `annotator_colors` (the cached regular-code highlighting!) |

**Profile (`perf_inlay.data`, ripgrep `defs.rs`/`standard.rs`/`walk.rs`, 55–103 ms/call):**
- **48.30%** `parameter_hints`, **21.84%** `type_hints`, **15.51%** `chaining_hints`, **6.01%** `value_hints` (4 separate full-file walks).
- **42.00%** `evaluate_cfg_lazy_cfg_evaluator` → **30.87%** `LazyCfgEvaluator::create_evaluator` → **27.01%** `Arc<CfgEvaluator>::unwrap_or_clone`!
- **38.54%** (`31.39%` + `7.15%`) `find_expanded_by_leaf` checking macro expansion mapping on every call/binding.

**Root causes:**
1. **`Arc::unwrap_or_clone` deep-clones `CfgEvaluator` on every AST node**: `LazyCfgEvaluator::create_evaluator` (`rover-core/src/psi/ext/rs_doc_and_attribute_owner.rs:1047-1075`) returns `Option<CfgEvaluator>` via `Arc::unwrap_or_clone(CfgEvaluator::for_crate(db, &*crate_))`. Because the crate's `CfgEvaluator` is cached in `RoverDb`, refcount is always >1, so every call deep-clones the entire `HashMap<String, HashSet<String>>` of cfg options! Worse, in `evaluate_cfg_lazy_cfg_evaluator` (line 588), unstubbed AST nodes (every expression, statement, and macro-expansion node) call `create_evaluator` *before* checking whether `self.raw_meta_items(db)` is empty! This single bug is **~41% of `semanticTokens/full`**, **~31% of `inlayHint`**, and **~8% of `edit_diag`**.
2. **Uncached `RsMacroExpansionHighlightingPass`**: `highlighting_colors` (`diagnostics.rs:66-85`) caches regular annotators per top-level item (`annotator_colors`, only 9.05% of time), but runs `RsMacroExpansionHighlightingPass::do_collect_information` uncached over the entire file on every request (90.63% of time, 900–1,111 ms even on warm repeats!). It also runs `RsErrorAnnotator` and `RsUnsafeExpressionAnnotator` inside attribute macro expansions even when only colors are requested.

### 3.4 Find References Max (30.5×: 5,368 ms vs 176 ms on tokio)

**Profile (`perf_refs_tokio.data`, tokio `run_fill_buf` `macro_rules!`, 5,955 ms cold / 553 ms warm vs RA 2.0 ms):**
- **58.84% (53.91% self!)**: `SyntaxNode::text()` → `GreenNode::write_text()` inside `ReferencesSearch::search_word` (`rs_element.rs:887`) — serializing every green tree in the workspace back to a `String` just to run `text.match_indices(word)` (4.99% self)!
- **35.17%**: `scope_roots` → `db.rust_syntax(file_id)` → `FileStore::parse_rust` — parsing **every unparsed `.rs` file** in the workspace, dependencies, and stdlib!

**Root causes:**
1. **Missing `MACRO` / `MACRO_2` arm in `use_scope`** (`rover-core/src/psi/ext/rs_element.rs:523-568`): local `macro_rules!` definitions fall into `_ => None` → `GlobalSearchScope::All` (entire workspace + dependencies + stdlib) instead of scoping non-`#[macro_export]` macros to their containing crate/module.
2. **Parsing before text filtering, and reconstructing text from GreenNode**: `scope_roots` (`rs_element.rs:575-605`) parses every file in scope *before* checking if raw `db.file_text(file_id)` contains the word, and `search_word` (`rs_element.rs:887`) calls `root.text()` (`GreenNode::write_text`) instead of reading the already-stored `Arc<str>` from `FileData`.

### 3.5 Document Symbols (p95 2.1×, max 7.3×: 114 ms vs 15.6 ms on serde)

**Profile (`perf_docsym.data`, serde `value.rs`/`impls.rs`/`private/de.rs`, 57–105 ms/call):**
- **87.73%**: `get_presentation_for_structure` → **76.72%** `RsTypeReference::get_stub_only_text` → **76.18%** `TypeSubstitutingPsiRenderer::append_type_reference` → **57.11%** `TyLowering::lower_type_reference` / `lower_ty` + **18.80%** `raw_multi_resolve_path` + **12.34%** `resolve_neighbor_paths_internal`!

**Root causes:**
1. **Expanding macros only to throw them away**: `presentation::structure` (`rover-lsp/src/engine/presentation.rs:48-65`) invokes `RsPsiStructureViewFactory` which constructs `RsStructureViewModel::new(..., expand_macros = true)` — expanding and formatting hundreds of macro-generated impls in `serde_core/src/de/{value,impls}.rs` right before `keep_in_file` discards every macro-expanded element!
2. **Running `TyLowering` when `Substitution` is empty**: `get_presentation_for_structure` (`rover-core/src/presentation/utils.rs:86-88`) calls `get_stub_only_text(db, &Substitution::empty(), true, true)`, which invokes `TypeSubstitutingPsiRenderer` → full `TyLowering` + path resolution even though the substitution is empty!

### 3.6 Workspace Symbol Search (p50 3.8×: 9.8 vs 2.6 ms; clap 33.8 vs 3.8 ms) & `FileStore`

**Profile (`perf_wsym.data`, clap 10 queries, 36–145 ms/call):**
- **96.21%**: `RoverDb::try_stub_index_all_keys` → `IndexStorage::all_keys` (`rover-db/src/index.rs`)
- **65.11%**: `RoverDb::in_scope` → `RoverDb::source_root` (29.29% self) → `DashMap<FileId, Arc<FileData>>::_get` (**36.75% self!**)
- **2.69%**: `CamelHumpMatcher::prefix_matches` (the actual query matching!)

**Root causes:**
1. **Single flat `DashMap<(IndexId, IndexKey), IndexBucket>`**: `IndexStorage` (`rover-db/src/index.rs:344-347`) mixes all stub and file indices into one DashMap. Every `workspace/symbol` scans *every key of every index* across workspace + deps + stdlib twice (once for classes, once for symbols), checking `db.source_root(file_id)` per bucket entry, then clones & sorts all matching `SmolStr`s before filtering!
2. **512-shard `DashMap<FileId, Arc<FileData>>` on hot path**: `FileStore` (`rover-db/src/files.rs:298`) hashes dense integer `FileId(u32)`s into a default-sharded DashMap. `_get::<FileId>` appears as **36.75% self** in `wsym`, **7.13% self** in `docsym`, **5.73% self** in `edit_diag`, and **3.25% self** in `comp_open1`.

### 3.7 Startup, Indexing, and DefMap Pipeline (clap ready 20.3 vs 3.4 s; loaded diag 8.82 vs 3.63 s)

**Profile (`perf_startup_clap.data`, clap `ready=22.86 s`, `root_diag=29.63 s`, 70,845 samples) + stderr timestamps:**

| Phase on `clap` | Wall time | Cause |
|---|---:|---|
| `rustc`/`rustup`/`cargo metadata` | ~1.3 s | 6 sequential probes incl. 3× `rustc --version --verbose` |
| `cargo check --workspace --all-targets --keep-going --features ...` | **7.2 s** | Extra `--features clap/derive,...` busts cargo's default target cache & checks all targets (36% of total CPU in `rustc`/`cargo`/`cc1`/`rust-lld`) |
| Stdlib `cargo metadata --offline` ×3 + `PersistentCaches` | ~0.9 s | 3 identical `cargo +stable metadata --offline` invocations |
| `indexed 11139 files` (`PackageIndexer`) | **10.7 s** | **O(N²) `Vfs::refresh`!** `rover-base/src/vfs.rs:864` scans all interned `state.ids` with `Path::starts_with` for each of 11,139 `Reload` ops (~62M `Path::starts_with` calls on 1 thread: `Path::_starts_with` 3.28% + `Components::next` 2.73% self = ~8–9 s wall time!) |
| `processUnprocessedMacros` → `Updated all DefMaps` | **4.9–5.9 s** | Runs *after* `Loaded`/`ready` is emitted; eagerly builds DefMaps for all workspace + dep crates while root-file diagnostics wait on `def_maps_build_lock` (explaining the 3–5 s gap between `ready` and `diagnostics of the loaded project` on **all 5 projects**!) |
| Rayon spin-waiting (`RsBackgroundTas` / `Rust-resolve-th`) | ~10% CPU | `crossbeam_epoch::with_handle` (4.93% self) + `Global::try_advance` (3.55% self) + `Injector::steal` (1.56% self) on 96-core host |

### 3.8 Memory: Peak RSS (2.19×: 4,346 vs 1,983 MiB) & Steady-State RSS (2.57×: 3,768 vs 1,468 MiB)

#### Allocator arena experiment (`ripgrep`, 35 files opened + closed)

| Allocator setting | Ready RSS | After DefMap + root diag | Steady (35 files) | Peak VmHWM |
|---|---:|---:|---:|---:|
| Default glibc malloc | 1,509 MiB | 2,356 MiB | 2,641 MiB | 2,551 MiB |
| `MALLOC_ARENA_MAX=2` | 1,512 MiB | 2,232 MiB | 2,499 MiB | 2,410 MiB (−5.5%) |
| `MALLOC_ARENA_MAX=4` | 1,512 MiB | 2,268 MiB | 2,507 MiB | 2,418 MiB (−5.2%) |

This proves that **~95% of the RSS gap is real live Rust heap**, not glibc arena inflation.

#### Heaptrack peak live heap breakdown (`ripgrep`, startup + DefMap + 3 files, 1,875.6 MiB peak heap)

| Peak Live Heap | Share | Subsystem | Top Allocation Sites |
|---:|---:|---|---|
| **755.5 MiB** | **40.3%** | **`crates_local_index` (`rover-toml`)** | `crates_local_index_service_impl.rs:1217` (282.0 + 53.5 MiB), `:1215` (199.0 + 104.3 MiB), `:1285 read_utf` (97.4 + 25.1 MiB, **12M+ allocs**), `:730` (25.7 MiB) |
| **541.9 MiB** | **28.9%** | **`DefMap` / `resolve2` / `SharedDefMaps`** | `per_ns_hash_map.rs:86 create_new_arrays` (58.6 + 40.9 MiB), `t_hash_map_base.rs:271 rehash` (19.5 MiB), `def_collector.rs` |
| **333.5 MiB** | **17.8%** | **`StubTrees` (`rover-db` / `rover-core`)** | `stubs.rs:476` (61.1 + 41.4 MiB), `stubs.rs:449` (26.7 + 18.1 MiB), `stub_serialization.rs:37 decode_stub_tree` (34.5 + 19.9 MiB) |
| **104.0 MiB** | **5.5%** | **`PersistentCache` raw blobs** | `persistent.rs:72 open` (42.2 + 32.9 MiB; **205 MiB on clap**!), `persistent.rs:199 save` (28.9 MiB) |
| **71.2 MiB** | **3.8%** | **`MacroExpansion` cache / overlay** | `shared_cache.rs` |
| **36.0 MiB** | **1.9%** | **`IndexStorage`** | `index.rs:374 update_file` (16.8 MiB) |
| **33.5 MiB** | **1.8%** | Everything else (VFS, AST, inference, diagnostics) | |

**Root causes of the 2.2–2.6× RSS gap:**
1. **Unconditional loading of the entire crates.io index (755.5 MiB / 40.3% of heap on startup!)**: `ProjectModel::install` (`project.rs:108`) constructs `CratesLocalIndexServiceImpl::new(db)`, which unconditionally calls `load_async()` (`crates_local_index_service_impl.rs:96`) and deserializes every crates.io crate and version into heap `Vec`/`String`s (~14M allocations) even when no `Cargo.toml` is open!
2. **80-byte slots in `PerNsHashMap` (541.9 MiB on ripgrep, ~1.5–2.5 GiB on serde/tokio/clap)**: `PerNsItem` (`per_ns_hash_map.rs:21-25`) stores unboxed `PerNs` (3 `Vec<VisItem>` = 72 bytes) inline, bloating *every* slot (including empty slots and `Single(ModPath)` slots) to **80 bytes** vs Kotlin's 8-byte reference slot! Plus `SharedDefMaps` (`shared_def_maps.rs:84`) caches duplicate `files` + `expansions` for every dependency crate in a global static map even outside unit tests (`rover-lsp` only ever has one `RoverDb`).
3. **72-byte `RsStubPayload` + 28-byte `StubNodeData` (333.5 MiB on ripgrep, ~800+ MiB on clap)**: unboxed `RsFunctionStub` (two `Option<SmolStr>` + `flags` + `Box` = 64 bytes) and `RsLitExprStub` pad every `RsStubPayload` (including `Placeholder`!) to 72 bytes.
4. **Permanent retention of `PersistentCache::data` (70–205 MiB)**: `PersistentCache` (`persistent.rs:58`) keeps the entire raw `.bin` file in `Box<[u8]>` in RAM forever even after decoding.
5. **Unbounded growth as files are opened (`serde`: 2,215 MiB → 4,828 MiB steady → 5,969 MiB peak)**: `FileData::rust` (`files.rs:50`) uses `OnceLock<Parse<RsFile>>` and never evicts parsed green trees of closed files; `CacheStorage::trees` (`cache.rs:192`) bounds entries per tree (50,000) with no total physical-tree cap; `RsResolveCache` (`rs_resolve_cache.rs:26`) has no size cap at all.

## 4. Ranked Optimization Opportunities

Ranked by expected scoreboard impact (number of losing metrics flipped to wins and magnitude of speedup/reduction) vs implementation risk:

| Rank | Task ID | Optimization | Target Metrics Flipped / Improved | Expected Gain | Risk |
|---:|---|---|---|---|---|
| 1 | `P01` | Incremental per-item diagnostics + single fused tree walk + skip color-only annotators + relocatable borrowck/liveness | Edit-to-diag (1-char & seeded), steady-state CPU | **50–100×** (3,092 ms → ≤ 30 ms) | Medium (cache invalidation correctness; test with `engine::incremental` + `noregress.py`) |
| 2 | `P02` | Interactive vs background priority lanes in `WorkerPool` + scoped `update_diagnostics` + debounced/guarded `process_changed_macros` | Completion p50/p95, hover-after-edit scaling, 6→0 cancelled completions | **4–5×** completion p50 (200 → ≤ 35 ms), **0** cancelled requests | Low–Medium |
| 3 | `P08` | Lazy `CratesLocalIndexServiceImpl` + drop `PersistentCache` raw RAM buffer + LRU eviction for closed-file ASTs & bounded caches | Peak RSS, steady RSS, startup CPU | **−900 to −2,000 MiB RSS** across projects | Low–Medium |
| 4 | `P09` | Compact `PerNsHashMap` (box `PerNs` + compact `ModPath`) + gate `SharedDefMaps` to unit tests + shrink `RsStubPayload`/`StubNodeData` | Peak RSS, steady RSS, DefMap build speed | **−500 to −1,200 MiB RSS** (brings peak RSS below RA's 1,983 MiB!) | Medium |
| 5 | `P03` | Fix `Arc<CfgEvaluator>::unwrap_or_clone` + attribute pre-check + per-macro-call cached highlighting + fast-path inlay macro lookup | Semantic tokens p50/p95/max, inlay hints p50/p95 | **8–10×** semantic tokens (529 → ≤ 55 ms), **1.7×** inlay hints | Low |
| 6 | `P07` | Fix O(N²) `Vfs::refresh` + lean Cargo sync (`fetch_build_scripts_info`, dedup probes) + open-file-first DefMap pipeline + cap Rayon threads | Ready time (clap 20.3 → ≤ 4.5 s), loaded diagnostics (8.8 → ≤ 3.5 s), CPU until ready | **2.5–4.5×** startup/loaded-diag | Medium |
| 7 | `P06` | Partition `IndexStorage` by `IndexId` with `SourceRootMask` + dense `FileId`-indexed `FileStore` | Workspace symbol p50 (9.8 → ≤ 2.0 ms), global DB lookup overhead | **5–15×** `wsym`, **5–7%** global CPU | Low |
| 8 | `P04` | Add `MACRO`/`MACRO_2` to `use_scope` + raw `file_text` prefilter before parsing + eliminate `GreenNode::write_text` in `search_word` | Find references max (5,368 → ≤ 50 ms) & p95 (21.6 → ≤ 12 ms) | **100×** worst-case references | Low |
| 9 | `P05` | `documentSymbol` without macro expansion (`expand_macros=false`) + skip `TyLowering` when `Substitution::is_empty()` | Document symbols p95 (12 → ≤ 5 ms) & max (114 → ≤ 12 ms) | **8–10×** worst-case doc symbols | Low |
| 10 | `P10` | Zero-alloc `Option<Arc<...>>` for `Substitution` & `BoundElement::assoc` + default `mimalloc` allocator in `rover-lsp` | Multi-threaded inference/diagnostics CPU (−24% contention), RSS (−5–10%) | **15–25%** multi-core throughput, lower allocator overhead | Low |

## 5. Parallel Execution Graph (`rover/plan/perf_tasks.json`)

The 10 tasks have strictly disjoint scopes for all tasks that can run concurrently:

- **Wave 1 (6 tasks in parallel)**: `P01`, `P02`, `P04`, `P06`, `P09`, `P10`
- **Wave 2 (3 tasks in parallel)**:
  - `P03` (after `P01`, shares `diagnostics.rs` / `annotator.rs` design)
  - `P07` (after `P06`, shares `rover-db/src/db.rs`)
  - `P08` (after `P06`, shares `rover-db/src/files.rs`)
- **Wave 3 (1 task)**:
  - `P05` (after `P03`, shares `rover-lsp/src/engine/presentation.rs`)

Every task preserves behaviour: verify each task with its targeted `cargo test`, its focused
`rover/tools/bench/micro.py` measurement, `rover/tools/bench/scoreboard.sh --quick`, and
`python3 ~/port/tools/noregress.py` (or the affected corpus areas during iteration, full run before wave merge).
