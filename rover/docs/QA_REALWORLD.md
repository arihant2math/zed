# Rover real-world evaluation (Q1)

Evaluation of `rover-lsp` (release build of worktree HEAD `541e7cd33d`) on real crates, as a user of
the Zed fork would experience it, with `rust-analyzer` 1.100.1 as the baseline. Nothing was fixed;
this document records what breaks, with evidence and minimal reproductions, for later tasks.

The scripts are in `rover/tools/qa/`; the raw aggregates of this run are in
`rover/tools/qa/results/` (`summary.json`, `diagnostics.json`, `panics.txt`).

## 1. Headline

| | Rover | rust-analyzer |
|---|---|---|
| Error-level diagnostics on 717 files that `cargo check` accepts | **19,709** (511 files, 71%) | – |
| Completion: expected item offered (298 positions) | **58.4%** | 88.6% |
| Completion requests failing with a panic | **46 / 298 (15%)** | 0 |
| Completion latency median / p95 | 82 ms / 1,790 ms | 16 ms / 72 ms |
| Go-to-definition: a target returned (306 positions) | 81.7% | 90.2% |
| Go-to-definition: agrees with rust-analyzer where both answer | 229 / 236 (97%) | – |
| Peak RSS (largest project, tokio) | **10.2 GiB** | 1.9 GiB |
| Server crashes (process exit) | 0 | 0 |

Five root causes explain almost everything a user notices:

1. **Enum variants are "private" when reached through a `use`** (incl. `Some`/`None`/`Ok`/`Err`
   from the prelude): 12,572 false `E0603` errors (64% of all), and the variants are missing
   from completion.
2. **Edition 2024 is read as edition 2015**: every 2024 crate *and the standard library itself*
   gets 2015 path semantics. Extern crates, `pub use submodule::Item` re-exports in std
   (`std::thread::sleep`, `std::num::ParseIntError`, `std::ptr::NonNull`) and in-crate
   re-exports stop resolving. This is the bulk of the 6,726 `Unresolved reference` errors.
3. **Items with a `#[diagnostic::...]` attribute disappear** (serde's `Serialize`,
   `Deserialize`, `Visitor`, ... and everything that depends on them).
4. **Stale stub-backed PSI after an edit round-trip**: 1,346 panics
   (`PsiNode(...) does not exist in the current file version`) in type inference, completion
   and inspections, once a file has been edited, analyzed, and edited back.
5. **Memory and completion payload size**: RSS grows without bound with every opened/edited
   file (to 6–10 GiB), and expression completion returns 7–16 thousand items (5–9 MB JSON,
   0.7–3 s).

## 2. Method

### Projects

| Project | Commit | Edition | Workspace `.rs` files analyzed | Notes |
|---|---|---|---|---|
| `BurntSushi/ripgrep` | `3e85c6c` | 2024 | 102 / 102 | |
| `serde-rs/serde` | `0233d41` | 2021 | 89 / 89 | proc-macro crate, macro-generated module tree |
| `tokio-rs/tokio` (workspace) | `b1ad429` | 2021 | 200 of 806 (seeded sample) | heavy `cfg` and macros |
| `rust-lang/rustlings` (CLI) | `e636ebe` | 2024 | 31 / 31 | clap derive, serde |
| `rustlings-sol` | `e636ebe` | 2024 | 95 / 95 | beginner code: the rustlings *solutions* as bins (`make_rustlings_sol.sh`) |
| `clap-rs/clap` (workspace) | `275db34` | 2024 | 200 of 301 (seeded sample) | macro-heavy: derive, `arg!`, `command!` |

All were shallow clones in `/tmp/qa`; `cargo check --workspace --all-targets` is clean for all
of them (ripgrep's `globset` bench needs nightly; files containing `#![feature(` are excluded),
so every rover error on these files is a false positive. trybuild compile-fail fixtures
(directories containing `.stderr` files) are excluded. Toolchain: rustc/cargo 1.100.1 stable.

### Harness (`rover/tools/qa/`)

- `lsp_client.py`: stdlib-only LSP client (Content-Length framing, answers server requests,
  samples `/proc/<pid>/status` VmRSS every 0.5 s, reads VmHWM at the end).
- `qa.py sample`: picks ~51 positions per project (17 per category, at most 2 per file per
  category, seed 0) from comment/string-masked source: **method** (`.name(`), **path**
  (`::name` outside `use`), **ident** (identifier uses in function bodies, not binding
  sites).
- `qa.py truth`: grep ground truth for go-to-definition: positions whose name has exactly one
  item definition (`fn/struct/enum/trait/type/const/static/mod/macro_rules!`) across the
  workspace, all dependency sources and `core`/`alloc`/`std`. Only 19 positions qualify
  (variants and fields are not indexed, so capitalized path segments are skipped); the main
  goto metric is therefore agreement with rust-analyzer.
- `qa.py run` per server and project, one at a time (no concurrent load):
  1. `initialize` (with `experimental.serverStatusNotification`), open the crate root file.
     *First diagnostics* = first `publishDiagnostics` for it; *ready* = first
     `experimental/serverStatus` with `quiescent: true` after loading (rover: message
     `Loaded N Cargo project(s)`); *diagnostics after ready* = first publish for the root
     file after that.
  2. Rover only: open every analyzed file, wait for its versioned diagnostics, then until
     none arrive for 0.5 s, record them, close it.
  3. For each position: `hover` and `definition` on the identifier, then delete the
     identifier (`didChange`), request completion (`triggerKind: Invoked`) at its start and
     check whether an item's `filterText`/`label`/`insertText`/`textEdit` (or the last `::`
     segment of the label) is the deleted name, record rank, count and JSON size; on a miss,
     retry once after 1 s; then restore the identifier.
- `qa.py report` (`summary.json`): per-project and aggregate numbers. Positions that
  rust-analyzer resolves to themselves (binding sites, 8 in total) are excluded from
  completion scores for both servers.
- `diagnostics.py` (`diagnostics.json`): groups rover diagnostics by code and message
  (backticked names replaced by `_`), with counts, frequent names and examples.
- `panics.py` (`panics.txt`): groups `RUST_BACKTRACE=1` panics in the server logs by location
  and top frames.
- `repro.py`, `edit_roundtrip.py`, `repro/diagnostics`, `repro/completion`: the minimal
  reproductions below.
- `run_all.sh [WORKDIR]` repeats the whole run (~30 min).

rust-analyzer ran with `checkOnSave: false` (no `cargo check` diagnostics), default settings
otherwise. Rover ran with default initialization options (external linter off).

## 3. Per-project numbers

Each cell is `rover / rust-analyzer`.

| | ripgrep | serde | tokio | rustlings | rustlings-sol | clap | all |
|---|---|---|---|---|---|---|---|
| ready (s) | 7.4 / 6.1 | 5.3 / 5.7 | 15.7 / 8.4 | 7.1 / 6.6 | 4.6 / 4.6 | 20.2 / 6.1 | |
| root-file diagnostics after ready (s) | 13.8 / 6.1 | 10.9 / – | 35.6 / 8.4 | 12.6 / – | 9.3 / – | 25.9 / 6.1 | |
| RSS at ready (MiB) | 1,606 / 1,059 | 1,313 / 910 | 2,881 / 1,441 | 1,935 / 953 | 1,041 / 773 | 3,205 / 1,182 | |
| peak RSS (MiB) | 6,777 / 1,399 | 6,067 / 1,283 | 10,233 / 1,893 | 6,677 / 1,178 | 2,822 / 922 | 9,027 / 1,474 | |
| completion hit % | 56 / 86 | 44 / 92 | 65 / 77 | 62 / 100 | 82 / 98 | 42 / 78 | 58.4 / 88.6 |
| – method | 71 / 100 | 47 / 100 | 47 / 82 | 65 / 100 | 82 / 100 | 24 / 82 | 55.9 / 94.1 |
| – path | 53 / 76 | 24 / 82 | 71 / 65 | 65 / 100 | 88 / 100 | 53 / 94 | 58.8 / 86.3 |
| – ident | 44 / 81 | 62 / 94 | 79 / 86 | 56 / 100 | 75 / 94 | 50 / 56 | 60.6 / 85.1 |
| completion panics / cancelled | 15 / 1 | 4 / 1 | 6 / 0 | 11 / 0 | 0 / 0 | 10 / 0 | 46 / 2 |
| completion median / p95 (ms) | 147 / 1,999 vs 18 / 69 | 126 / 1,522 vs 17 / 178 | 146 / 2,411 vs 26 / 70 | 104 / 1,784 vs 15 / 71 | 54 / 590 vs 9 / 19 | 57 / 1,928 vs 12 / 376 | 82 / 1,790 vs 16 / 72 |
| largest completion payload (KiB) | 4,886 / 402 | 4,837 / 411 | 9,212 / 392 | 4,963 / 330 | 4,731 / 266 | 4,956 / 438 | |
| hover present % | 96 / 94 | 65 / 92 | 82 / 82 | 92 / 100 | 92 / 100 | 63 / 80 | 81.7 / 91.5 |
| definition present % | 96 / 94 | 65 / 88 | 82 / 80 | 92 / 98 | 92 / 100 | 63 / 80 | 81.7 / 90.2 |
| definition median (ms) | 1 / 5 | 1 / 4 | 1 / 1 | 1 / 5 | 1 / 3 | 1 / 1 | |
| goto vs grep truth (n) | 2/2 vs 2/2 | 3/3 vs 3/3 | 4/5 vs 4/5 | 1/1 vs 1/1 | 6/6 vs 6/6 | 2/2 vs 1/2 | 18/19 vs 17/19 |
| rover error diagnostics | 3,405 | 7,922 | 2,251 | 525 | 133 | 5,473 | 19,709 |
| files with ≥1 rover error | 83/102 | 65/89 | 141/200 | 27/31 | 23/95 | 172/200 | 511/717 |
| rover diagnostics per file, median (s) | 0.27 | 0.19 | 0.14 | 0.17 | 0.03 | 0.16 | 0.12 |

Observations:

- Rover publishes diagnostics for a freshly opened file within 0.02–0.26 s, before the project is
  loaded; the diagnostics that reflect the loaded project arrive 5–20 s *after* the server
  reports ready (tokio: 36 s after start). rust-analyzer publishes at ready time.
- Rover's time to ready is comparable to rust-analyzer's on small projects and 2–3× slower on
  tokio and clap (it runs `cargo metadata` five times and `cargo check --workspace --all-targets` for
  build scripts during loading; see the server log).
- Go-to-definition is fast (median 1 ms) and, where both servers answer, rover agrees with
  rust-analyzer 229/236 times. The 7 disagreements are all trait methods: rover jumps to the
  trait declaration (`ToString::to_string`, `TryInto::try_into`, `Into::into`,
  `Clone::clone`, `str::parse`), rust-analyzer to the impl that is called. Rover answers 14
  positions rust-analyzer does not, mostly in code rust-analyzer does not analyze
  (cfg-disabled files and items such as clap's `unstable-shell-tests` tests, some macro
  inputs); rover resolves inside cfg-disabled code, which helps navigation. rust-analyzer answers 40 positions rover does not; they are the resolution
  failures of §6.
- No server process died. All panics are caught per request/inspection; their effect is an
  error response (completion) or silently missing inspection results (diagnostics).
- Request cancellation by background macro expansion (`the request was cancelled by a
  change`) happened on 2 of 306 completions in this run (6 of 51 in an earlier smoke run on
  ripgrep); a retry after 1 s succeeded once.

## 4. Crash signatures

No process crashes. 1,346 panics were logged, all one family: a stub-backed `PsiNode`
handle outlives the file version it was created from.

| Count | Location | Entry point | Projects |
|---|---|---|---|
| 555 | `rover-core/src/psi/element.rs:290` (`syntax_node`) | `RsFunction::value_parameter_list` from method-call resolution in type inference | all |
| 489 | `element.rs:290` | `stub_child` ← `type_parameter` ← `ImplLookup::confirm_candidate` (trait selection) | all |
| 139 | `element.rs:271` (`syntax`) | `RsDocComment` ← `raw_meta_items` ← `RsDeprecationInspection` | all |
| 103 | `element.rs:290` | `stub_child` ← `get_generic_parameters` ← `TyLowering::instantiate_path_generics` | clap, serde, ripgrep |
| 22 | `element.rs:271` | `AnyRsItemElement::vis` ← `is_visible_completion_variant` (completion) | 4 projects |
| 14, 11, 5, 4, 4 | `element.rs:271/290` | `RsWrongLifetimeParametersNumberInspection`, `RsHighlightingAnnotator::color_for`, `AnyRsMod::edition` ← `classify_path`, ... | |

Representative trace (completion; RUST_BACKTRACE=1, release build):

```
thread 'rover-lsp-worker-1' panicked at crates/rover-core/src/psi/element.rs:290:32:
PsiNode(STRUCT_ITEM@38728..38947 TreeId(file 63) stub) does not exist in the current file version
   2: PsiNode<RsNode>::stub_child::<RsTypeParameterList, AnyRsGenericDeclaration>
   3: <AnyRsGenericDeclaration as RsGenericDeclarationExt>::get_generic_parameters
   4: TyLowering::instantiate_path_generics
   5: TyLowering::lower_ty
   6: TyLowering::lower_type_reference
   7: RsTypeInferenceWalker::infer_dot_expr_type
  ...
  24: RsInferenceContext::infer
  27: rover_core::types::infer::type_inference::infer_types_in
  28: CacheStorage::get_or_compute_impl (self_inference_result)
  30: <PsiNode<RsExpr> as ExtensionsPsiElementExt>::inference
  31: <PsiNode<RsExpr> as ExtensionsRsExprExt>::expected_type
  32: RsBoolCompletionProvider::add_completion_variants
  ...
  37: rover_lsp::engine::completion::complete
  41: Server::spawn_request<Completion>
```

All groups with traces: `rover/tools/qa/results/panics.txt`.

**Minimal reproduction** (`rover/tools/qa/edit_roundtrip.py`, project
`rover/tools/qa/repro/diagnostics`, file `src/stale_stub.rs`):

```rust
pub struct State { items: Vec<u8> }

impl State {
    pub fn new() -> Result<State, ()> {
        let state = State { items: Vec::new() };
        Ok(state)            // delete `Ok`, wait for diagnostics, type `Ok` again
    }
    pub fn len(&self) -> usize { self.items.len() }
    pub fn twice(&self) -> usize { self.len() + self.len() }
}
```

```
$ edit_roundtrip.py --binary rover-lsp repro/diagnostics src/stale_stub.rs 7 8 2
removed 'Ok', restored; 1 diagnostics, 26 stale-node panics
  PsiNode(FUNCTION@173..232 TreeId(file 27) stub) does not exist in the current file version
$ edit_roundtrip.py --no-wait ...      # restore sent before the intermediate version is analyzed
removed 'Ok', restored; 1 diagnostics, 0 stale-node panics
```

`FUNCTION@173..232` is `len` at its offsets in the *intermediate* text (2 bytes shorter). The
intermediate version's stub-backed handles survive in a cache that is keyed so that the restored
text (same content as the original, hence possibly the same stub/tree identity) is served stale
handles. Every user edit followed by undo, or any typing that returns to an earlier text, hits
it. Suspected subsystems: `rover-db` cache invalidation for stub indices / `TreeId` reuse,
`rover-core::psi::element` stub handles, the inference cache (`self_inference_result`).

## 5. False-positive diagnostics

19,709 error-level diagnostics on code that compiles; per project in §3. Grouped
(`results/diagnostics.json`):

| # | Count | Files | Diagnostic | Most frequent names | Root cause |
|---|---|---|---|---|---|
| 1 | 12,572 | 390 | `E0603 Item `_` is private` | `Some` 2,934, `Ok` 1,696, `None` 1,189, `Err` 825, `Str` 718, `I32` 389 | A: variant visibility through `use` |
| 2 | 6,726 | 362 | `Unresolved reference: `_`` | `Command` 1,002, `Arg` 732, `ArgAction` 600, `Self` 539, `Error` 425, `Visitor` 229, `clap` 156, `NonNull` 65, `anyhow` 20 | B: edition 2024 read as 2015; C: `#[diagnostic::*]` items dropped; D: cfg-disabled code |
| 3 | 205 | 81 | `E0277 the trait bound `X: PointeeSized` is not satisfied` | on `impl Display/Debug for X` | E: `PointeeSized` has no built-in impl |
| 4 | 45 | 20 | `E0308 mismatched types` | `Error::Partial(errs.clone())` with `ref errs` | F: `ref` binding under `match *self` |
| 5 | 35 | 7 | `No such field` | fields behind `#[cfg(windows)]` | D |
| 6 | 22 | 2 | `E0603 Function `_` is private` | `pub(crate) fn` in `tests/common.rs` | G: file owned by the wrong crate |
| 7 | 14 | 12 | `E0603 Module `_` is private` | `core::task::{ready, poll_fn}` | B (std) |
| 8 | 34 | 6 | parser errors (`'[' expected, got '!'`, ...) | `match x { #![attr] ... }` | H: inner attributes in match arms |
| 9 | 10 | 3 | `Unused import` | serde `use` of items rover cannot resolve | C (cascade) |
| 10 | 9 + 8 | 10 | `Use of moved value`, `Cannot move` | `self.path` (a `&Path`), closures capturing `Copy` refs | borrow checker, not reduced |
| 11 | 7 | 5 | `E0658 `let` expressions in this position are unstable` | let chains | B |
| 12 | 4 | 1 | `E0747 Constant provided when a type was expected` | `fn usize(..) -> Result<usize, _>` | I: value-namespace fn shadows a primitive type |
| 13 | 2 | 1 | `This feature is only available in Edition 2018` | `async fn` | B |
| 14 | 9 | 8 | `E0004 Match must be exhaustive` (3), `E0061` arity (4), `E0463 Can't find crate for `proc_macro`` (1), `Cannot borrow immutable local variable` (1) | | not reduced; mostly cfg-dependent signatures (tokio `#[cfg(tokio_unstable)]` arguments), clap examples; cascades |

Warnings are a minor problem by comparison: 119 in total, mostly `Binding `_` is never used` (52)
and `Variable `_` is never used` (19) in cfg-disabled or macro code.

Minimal reproductions: crate `rover/tools/qa/repro/diagnostics` (edition 2024, compiles cleanly
with `cargo check --all-targets`); run `repro.py --binary rover-lsp repro/diagnostics src/*.rs
tests/it.rs`.

**A. Enum variants reached through `use` are private** (`src/variant_reexport.rs`,
`src/prelude_variants.rs`):

```rust
mod inner { pub enum Mode { Auto, Never } }
mod reexport { pub use super::inner::Mode::{self, Auto, Never}; }   // E0603 Item `Auto` is private (x2)
mod user {
    use super::reexport::*;
    pub fn f() -> Mode { Auto }                                     // E0603 Item `Auto` is private
}
pub fn g(x: Option<i32>) -> Result<i32, ()> { Ok(x.unwrap_or(0)) }  // E0603 Item `Ok` is private
```

Variants carry no visibility modifier and must inherit the enum's visibility; rover treats them as
private to the enum's module. The prelude imports `Option::{self, None, Some}` and
`Result::{self, Err, Ok}` exactly this way, so every use of them in every crate is flagged. The
same filter removes variants from completion (§6). Suspected: `RsVisibilityOwner::vis` /
`is_visible_from` for `RsEnumVariant` in `rover-core::psi::ext::rs_visibility`, and the
visibility of variant imports in the def-map (`rover-core::resolve2`).

**B. Edition 2024 is treated as 2015** (`src/edition_2024.rs`, `src/std_reexport.rs`):

```rust
pub async fn answer() -> u8 { 42 }                // This feature is only available in Edition 2018
pub fn over(x: Option<u64>, limit: Option<u64>) -> bool {
    if let Some(a) = x && let Some(max) = limit { // E0658 `let` expressions in this position are unstable
        return a > max;
    }
    false
}
pub fn pause() -> Result<u32, std::num::ParseIntError> {   // Unresolved reference: `ParseIntError`
    std::thread::sleep(std::time::Duration::from_millis(1)); // Unresolved reference: `sleep`
    "1".parse()
}
```

A 2024 crate with `anyhow = "1"` also gets `Unresolved reference: anyhow` on `use anyhow::Result;`
(edition 2021: resolves). Cause: `clean_edition` in
`rover-cargo/src/toolchain/impl_/cargo_metadata.rs` maps every unknown edition string to
`Edition2015`, and `Edition` (`rover-cargo/src/project/workspace/cargo_workspace.rs`) has no
`Edition2024` (faithful to the old Kotlin `CargoMetadata.cleanEdition`). `core`, `alloc` and `std`
are edition 2024 in this toolchain, so std's `pub use functions::sleep;`, `pub use
error::ParseIntError;`, `pub use non_null::NonNull;` become crate-relative 2015 paths and fail.
In 2024 crates `use submodule::Item` in non-root modules and extern crate names fail the same way
(clap: `Command`, `Arg`, `ArgAction`, `ErrorKind`, ...; rustlings: `anyhow`, `clap`, `serde`,
`crossterm`; ripgrep: `bstr`, `grep_matcher`). Also `rover-toml` offers only 2015/2018/2021 for
`edition` completion. Needs `Edition2024` (and 2024 semantics: let chains, prelude
`rust_2024`, `unsafe extern`, RPIT capture rules, `gen` keyword) through `rover-cargo`,
`rover-core` (edition checks, prelude selection) and the parser.

**C. Items with `#[diagnostic::...]` attributes vanish** (`src/diagnostic_attr.rs`):

```rust
#[diagnostic::on_unimplemented(message = "`{Self}` cannot be visited")]   // Unresolved reference: `diagnostic`
pub trait Visit { fn visit(&self) -> u8; }

#[cfg_attr(not(no_such_cfg), diagnostic::on_unimplemented(message = "no"))] // Unresolved reference: `diagnostic`
pub trait Expected { fn expected(&self) -> u8; }

pub fn f<V: Visit + Expected>(v: V) -> u8 {   // Unresolved reference: `Visit`, `Expected`
    v.visit() + v.expected()
}
```

The `diagnostic` tool-attribute namespace is treated as an (unresolvable) attribute macro and the
item is dropped as if its expansion failed. serde puts `#[diagnostic::on_unimplemented]` on
`Serialize`, `Deserialize`, `Serializer`, `Deserializer`, `Visitor`, `Expected`, ..., which
produces the `Self` (539), `Error`, `Visitor`, `Deserializer` cascades in serde (2,213 errors)
and the missing completions/hovers there. std uses `#[diagnostic::do_not_recommend]` on impls,
which may drop trait impls as well (unverified). Suspected: built-in/tool attribute handling in
`rover-core::macros` (attribute-macro detection) and `rover-core::resolve2` item collection;
`rustc`'s list of tool namespaces is `rustfmt`, `clippy`, `diagnostic`, `rust_analyzer`, plus
`#![register_tool]`.

**D. Diagnostics in cfg-disabled code** (`src/cfg_field.rs`):

```rust
pub struct Entry { depth: usize, #[cfg(windows)] metadata: u64 }
impl Entry {
    #[cfg(windows)]
    pub fn new(depth: usize, md: u64) -> Entry { Entry { depth, metadata: md } }  // No such field
    #[cfg(not(windows))]
    pub fn new(depth: usize) -> Entry { Entry { depth, #[cfg(windows)] metadata: 0 } } // No such field
}
```

Rover marks the code "Conditionally disabled" (hint) but still runs error inspections inside it,
and the cfg-disabled field initializer in an *enabled* function is checked against the struct. Also
the source of `tracing` (tokio optional dependency) and `unix`/windows-only path errors.
Suspected: `rover-ide` inspection framework (skip cfg-disabled elements),
`RsStructLiteral` field checks in the error annotator.

**E. `PointeeSized`** (`src/display_impl.rs`): `impl std::fmt::Display for ParseSizeError {}` gives
`E0277 the trait bound `ParseSizeError: PointeeSized` is not satisfied`. The new sized hierarchy
(`MetaSized`/`PointeeSized` supertraits in core) needs built-in impls for all types in
`rover-core::resolve::impl_lookup` (like `Sized`).

**F. `ref` bindings under `match *self`** (`src/clone_ref_binding.rs`):

```rust
impl Clone for Error {
    fn clone(&self) -> Error {
        match *self {
            Error::Partial(ref errs) => Error::Partial(errs.clone()),          // E0308 mismatched types
            Error::WithDepth { depth, ref err } => Error::WithDepth { depth, err: err.clone() }, // E0308
            Error::Io => Error::Io,
        }
    }
}
```

`errs: &Vec<Error>`, so `errs.clone()` is `Vec<Error>` via `Vec: Clone`; rover probably picks
`<&Vec<Error> as Clone>::clone` (autoref order) or mistypes the `ref` binding. Suspected:
`rover-core::types::infer` pattern binding modes / method probing order.

**G. Shared `tests/common.rs`** (`tests/common.rs`, `tests/it.rs`): `mod common;` in `tests/it.rs`
with `pub(crate) fn helper()` in `tests/common.rs`: `E0603 Function `helper` is private`. Cargo
also auto-discovers `tests/common.rs` as its own test target; rover analyzes the file as part of
that crate instead of (or as well as) `it`, so `pub(crate)` looks foreign. Suspected: file → crate
ownership in `rover-core::crate_` / `rover-cargo` target discovery (prefer the crate that includes
the file as a module over a crate rooted at it, or analyze in every owning crate).

**H. Inner attributes in match expressions** (`src/match_inner_attr.rs`):
`match x { #![allow(unreachable_patterns)] 0 => 1, _ => 2 }` produces four parser errors,
`Unresolved reference: allow` and a bogus unused-binding warning. Suspected: `rover-syntax`
match-arm-list grammar (`RustParser.bnf` `MatchBody` predates this syntax).

**I. Function named like a primitive** (`src/fn_named_like_type.rs`):
`pub fn usize(v: &str) -> Result<usize, ()>` gives `E0747 Constant provided when a type was
expected`: the generic argument `usize` resolves in the value namespace to the function.
Suspected: `rover-core::resolve` generic-argument namespace selection
(type namespace first, primitive types as a fallback).

## 6. Completion and go-to-definition vs rust-analyzer

Completion (298 positions, binding sites excluded): both find the item 156 times, only
rust-analyzer 108, only rover 18. Rover's misses by class (manual triage of the 108):

| Class | ~Share | Example (`file: text`) | Cause |
|---|---|---|---|
| request panicked | 46 positions | everything after an earlier edit in the same file | §4 |
| enum variants missing after `Enum::` | ~20 | ripgrep `SortModeKind::Path`, serde `Token::Str`, tokio `SeekFrom::Start`, rustlings-sol `Ordering::Greater` | A (variants filtered as private; only blanket-impl assoc items such as `from`, `try_from`, `borrow` are offered) |
| prelude variants missing in expression position | ~12 | `Some(5)`, `Ok(())`, `Err(e)` (7,500+ items offered, none of them `Some`) | A |
| methods on std/dep types missing (0 items) | ~20 | `split_iterator.next().unwrap()`, `handle.join().unwrap()`, `c.len_utf8()`, `thread::spawn`, `thread::Builder::new()` | B (std as 2015), C |
| serde trait methods missing | ~10 | `visitor.visit_str(v)`, `serializer.serialize_u32(u)` (only `into`, `try_into`, `type_id` offered) | C |
| clap builder API missing | ~12 | `Command::new(..).version(..)`, `m.get_one::<String>(..)`, `Arg::new(..)` | B (clap is 2024) |
| cancelled by background macro expansion | 2 | `cmd.arg("--in0")` | §3 |

Minimal completion reproductions: crate `rover/tools/qa/repro/completion` (`$0` marks the caret;
`repro.py --binary rover-lsp repro/completion src/<file>`):

| File | Caret | Rover | rust-analyzer |
|---|---|---|---|
| `complete_variant.rs` | `Mode::$0 =>`, `Mode` imported from a sibling module | `from, try_from, borrow, borrow_mut, into, try_into, type_id` (no `Auto`, `Never`) | `Auto, Never` |
| (same, enum in the same module) | | `Auto, Never, from, ...` | |
| `complete_expr.rs` | `$0(x)` returning `Option<i32>` | 7,463 items, 1.7 s, no `Some` | 120 items, 46 ms, `None`, `Some`, `Ok`, `Err` among the first six |
| `complete_module.rs` | `std::thread::$0(...)` | `Result` only | 20 items (`Builder`, `JoinHandle`, `sleep`, `spawn`, ...) |
| `complete_chain.rs` | `s.split(' ').next().$0` | 0 items | 152 items (`expect`, `unwrap`, ...) |
| `complete_bound.rs` | `visitor.$0` with `V: Visitor` (local trait) | `visit_str, into, try_into, type_id` (correct) | same |

Completion latency and size: method and path completions are fine (median 72/46 ms, at most
~0.5 s). Expression (ident) completion returns every reachable item including all auto-import
candidates: median 7,680 items, 4.7 MB, 705 ms; p90 2.0 s; max 16,088 items / 9.2 MB / 3.2 s
(tokio). rust-analyzer returns a median of 160 items (274 KB) in 19 ms and marks the list
`isIncomplete`. Zed re-requests on every keystroke, so this is user-visible lag even without
the bugs above. Suspected: `rover-lsp::engine::completion` (no result limit, no
`isIncomplete`), `rover-ide` auto-import completion provider.

Go-to-definition: covered in §3. Misses (rust-analyzer only, 40) are the same causes: std items
behind 2024 re-exports (B), serde traits (C), clap's API (B), and methods on results of generic
calls (`i128::deserialize(..).unwrap()`, `handle.join().unwrap()`). On the 19 grep-truth
positions rover is right 18 times, rust-analyzer 17 (both miss tokio's `recv_all` on a
`cfg`-gated type; rust-analyzer misses clap's `hidden_longs_aliases` in a cfg-disabled file).

Hover: present for 81.7% (rust-analyzer 91.5%), absent exactly where definition is absent;
5 rover hovers show `<unknown>` types.

## 7. Memory

RSS grows monotonically for the life of the server and is never returned:

- tokio: 1.4 GiB at 18 s, 2.9 GiB at ready + first diagnostics, then +15–25 MiB for every file
  opened and closed (4.5 GiB after 200 files), then +1.5–2.5 GiB within seconds once edits start,
  10.2 GiB at the end of the run (rust-analyzer: 1.9 GiB peak).
- rustlings-sol (95 tiny files): 1.0 GiB at ready, 1.3 GiB after diagnostics, 2.8 GiB peak.

Closing a file does not release anything, and the jump on the first edit suggests whole
per-revision caches (stub trees, inference, def maps) are retained per revision. Suspected:
`rover-db` revision/cache garbage collection (`CacheStorage` entries for old revisions), overlay
handling in `rover-base::vfs`. Timelines: `rss_timeline_kb` in the per-run JSON.

## 8. Prioritized problems

| # | Problem | Impact | Suspected subsystem | Evidence |
|---|---|---|---|---|
| 1 | Enum variants private through `use` (incl. prelude `Some/None/Ok/Err`) | 64% of all false errors; red squiggles on nearly every file of every project; variants missing from completion | `rover-core` visibility of `RsEnumVariant` (`rs_visibility`, def-map import visibility) | §5 A, `repro/diagnostics/src/variant_reexport.rs`, `prelude_variants.rs` |
| 2 | Edition 2024 parsed as 2015 (projects and std) | Thousands of unresolved references; std re-exports and extern crates missing from completion/goto; bogus edition/let-chain errors | `rover-cargo` `Edition` + `clean_edition`; edition-dependent logic in `rover-core`, `rover-syntax`; `rover-toml` edition completion | §5 B, `edition_2024.rs`, `std_reexport.rs` |
| 3 | Stale stub-backed PSI after edit round-trips | 1,346 panics; 15% of completions fail; inspections silently dropped after any edit + undo | `rover-db` cache/stub invalidation, `rover-core::psi::element` | §4, `edit_roundtrip.py` |
| 4 | `#[diagnostic::*]` attributed items dropped | serde unusable (2,213 false errors, completion/goto broken on its traits); possibly std impls | `rover-core::macros` attribute classification, `resolve2` item collection | §5 C, `diagnostic_attr.rs` |
| 5 | Unbounded memory growth | 6–10 GiB after a few minutes on mid-size projects | `rover-db` revision GC, cache retention | §7 |
| 6 | Huge expression-completion lists | 5–9 MB, 0.7–3 s per keystroke | `rover-lsp` completion conversion (limit + `isIncomplete`), `rover-ide` auto-import provider | §6 |
| 7 | Errors reported inside cfg-disabled code | `No such field`, unresolved optional deps (tokio `tracing`), platform modules | `rover-ide` inspection framework, error annotator | §5 D, `cfg_field.rs` |
| 8 | `PointeeSized` bound unsatisfied | 205 errors, one per `impl Display/Debug` | `rover-core` impl lookup built-in impls | §5 E, `display_impl.rs` |
| 9 | Meaningful diagnostics 5–20 s after ready; ready 2–3× slower than rust-analyzer on tokio/clap | slow first impression | `rover-lsp::engine::project` loading (4× `cargo metadata`, build-script `cargo check`), diagnostics refresh after `Loaded` | §3 |
| 10 | Shared `tests/common.rs` owned by the wrong crate | false `E0603` on test helpers | `rover-core::crate_` file → crate mapping | §5 G, `tests/it.rs` |
| 11 | Type mismatch with `ref` bindings under `match *self` | 45 `E0308` | `rover-core::types::infer` binding modes / method probe | §5 F, `clone_ref_binding.rs` |
| 12 | Inner attributes in match bodies not parsed | parser errors in serde_derive | `rover-syntax` grammar | §5 H, `match_inner_attr.rs` |
| 13 | Generic argument resolves to a same-named function | `E0747` | `rover-core::resolve` namespaces | §5 I, `fn_named_like_type.rs` |
| 14 | Borrow-checker false positives (`Use of moved value`, `Cannot move`) | 17 | `rover-core` borrowck (copy-ness of `&T` captured by closures) | `results/diagnostics.json` examples (ripgrep `decompress.rs:62`, `walk.rs:2105`, `printer/json.rs:712`) |
| 15 | Requests cancelled by background macro expansion | occasional empty completion | `rover-lsp` cancellation (macro-expansion writes bump the global revision) | §3 |

Items 1, 2 and 4 together account for ~98% of the false errors and most completion/goto gaps,
and should be re-measured first after fixing; several smaller groups (unused imports, `Self`,
borrow-checker) are likely cascades of them.

## 9. Repeating the run

```
rover/tools/qa/run_all.sh /tmp/qa                    # all projects, ~30 min, results in /tmp/qa/out
rover/tools/qa/run_all.sh /tmp/qa ripgrep serde      # a subset
python3 rover/tools/qa/qa.py report /tmp/qa/out      # tables of §3
python3 rover/tools/qa/diagnostics.py /tmp/qa/out    # groups of §5
python3 rover/tools/qa/panics.py /tmp/qa/out/logs    # groups of §4
python3 rover/tools/qa/repro.py --binary rover-lsp rover/tools/qa/repro/diagnostics src/prelude_variants.rs
python3 rover/tools/qa/edit_roundtrip.py --binary rover-lsp rover/tools/qa/repro/diagnostics src/stale_stub.rs 7 8 2
```

`run_all.sh` needs network access for the clones (skipped when present), `cargo`, `rustup` with
the `rust-analyzer` and `rust-src` components, and Python 3.10+. Positions are deterministic
(seed 0) for a given checkout of each project; the projects were not pinned, so later runs on
newer upstream commits will sample different positions.
