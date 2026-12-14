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

---

# Q2 re-run after the real-world fixes (2026-12-10)

Same projects, commits (ripgrep `3e85c6c`, serde `0233d41`, tokio `b1ad429`, rustlings `e636ebe`,
clap `275db34`; the upstream `HEAD`s had not moved), seeds and sampled positions as §2; `rustlings-sol` is
regenerated from rustlings. Server: release `rover-lsp` of worktree HEAD `0020860fbb` (after RW1–RW5)
against rust-analyzer 1.100.1; same harness, same flags. Raw aggregates:
`rover/tools/qa/results/q2-rerun/` (`summary.json`, `diagnostics.json`; `panics.txt` is a one-line
note because no panic was logged).

Caveats:

- **HEAD `0020860fbb` does not build.** `cargo build --release -p rover-lsp` fails in `rover-ide`:
  `crates/rover-ide/src/completion/rs_doctest_injection_completion_contributor.rs:141` builds a
  `CompletionParameters` without the field `out_of_scope_items_limit` that RW5 added
  (`E0063`). Nothing was fixed in the worktree; the evaluated binary was built from a copy of
  `rover/` in `/tmp/qa-q2/rover-src` whose only difference is the added line
  `out_of_scope_items_limit: parameters.out_of_scope_items_limit,` in that initializer.
  (See `REQUESTS` in the report.)
- The machine was shared with other agents. Rust-analyzer's own times were 1.0–1.9× its Q1 times
  (ready: ripgrep 6.1 → 11.5 s, serde 5.7 → 7.9 s, tokio 8.4 → 11.0 s), so absolute timings of both
  servers are noisy; compare ratios and trends, not single seconds. In this run rover's `cargo check`
  for build scripts also started with cold `target/` directories in the freshly copied projects.
- One file counted in the 399 errors is not a false positive: rustlings'
  `tests/test_exercises/exercises/compilation_failure.rs` (a deliberately broken fixture, 1 parser error).
- Request cancellation is unchanged (2 of 306 completions, one recovered by the 1 s retry).

## Q2.1 Headline: before / after

| Metric | Q1 rover | **Q2 rover** | Q1 rust-analyzer | Q2 rust-analyzer |
|---|---|---|---|---|
| Error diagnostics on 717 files that `cargo check` accepts | 19,709 | **399** (−98%) | – | – |
| Files with ≥1 false error | 511 / 717 (71%) | **71 / 717 (10%)** | – | – |
| Completion: expected item offered (298 positions) | 58.4% | **94.6%** | 88.6% | 88.6% |
| – method / path / ident | 55.9 / 58.8 / 60.6% | **95.1 / 93.1 / 95.7%** | 94.1 / 86.3 / 85.1% | 94.1 / 86.3 / 85.1% |
| Completion requests failing with a panic | 46 / 298 (15%) | **0** | 0 | 0 |
| Completion requests cancelled | 2 | 2 (1 recovered by retry; hit rate after retry 95.0%) | 0 | 0 |
| Completion latency median / p95 | 82 ms / 1,790 ms | **120 ms / 537 ms** | 16 / 72 ms | 21 / 129 ms |
| – by category, median / p90 / max | method 72 ms, path 46 ms (Q1 §6) | method 198 / 402 / 6,515 ms; path 82 / 297 / 1,708 ms; ident 107 / 265 / 1,644 ms | – | method 25 / 67 / 392 ms; path 14 / 59 / 273 ms; ident 27 / 78 / 430 ms |
| Completion items, median (ident Q1: 7,680) | – | 92 overall (ident 141, method 71, path 22) | 59 | 59 |
| Largest completion payload | 9,212 KiB | **227 KiB** (median 37 KiB) | 392–438 KiB | 438 KiB |
| Go-to-definition: a target returned (306 positions) | 81.7% | **94.8%** | 90.2% | 90.2% |
| Hover present | 81.7% | **94.8%** (1 `<unknown>` type, was 5) | 91.5% | 91.5% |
| Definition agrees with rust-analyzer where both answer | 229 / 236 (97.0%) | 266 / 275 (96.7%) | – | – |
| Definitions only rust-analyzer returns / only rover returns | 40 / 14 | **1** / 15 | | |
| Definition vs grep truth (19 positions) | 18 / 19 | 18 / 19 | 17 / 19 | 17 / 19 |
| Completion: only rover hits / only rust-analyzer hits | 18 / 108 | **22 / 4** | | |
| Peak RSS, largest project | 10.2 GiB (tokio) | **5.7 GiB (clap)**; tokio 4.2 GiB | 1.9 GiB | 1.9 GiB (tokio) |
| Server crashes | 0 | 0 | 0 | 0 |
| Stale-PSI panics logged (`does not exist in the current file version`) | 1,346 | **0** | | |
| Rover diagnostics per file, median | 0.12 s | 0.19 s | | |

Per project (`rover / rust-analyzer`; Q1 values in brackets):

| | ripgrep | serde | tokio | rustlings | rustlings-sol | clap |
|---|---|---|---|---|---|---|
| rover error diagnostics | 73 [3,405] | 107 [7,922] | 156 [2,251] | 10 [525] | 0 [133] | 53 [5,473] |
| files with ≥1 error | 18/102 [83] | 13/89 [65] | 24/200 [141] | 6/31 [27] | 0/95 [23] | 10/200 [172] |
| ready (s) | 14.3 / 11.5 [7.4 / 6.1] | 10.3 / 7.9 [5.3 / 5.7] | 24.3 / 11.0 [15.7 / 8.4] | 8.1 / 8.2 [7.1 / 6.6] | 7.0 / 6.4 [4.6 / 4.6] | 26.7 / 6.6 [20.2 / 6.1] |
| root-file diagnostics after ready (s) | 27.3 [13.8] | 20.3 [10.9] | 53.1 [35.6] | 14.8 [12.6] | 13.8 [9.3] | 34.0 [25.9] |
| first diagnostics (s) | 0.73 [0.27] | 0.12 | 0.27 | 0.12 | 0.02 | 0.07 |
| RSS at ready (MiB) | 2,588 / 1,053 [1,606] | 2,332 / 914 [1,313] | 3,878 / 1,465 [2,881] | 2,872 / 952 [1,935] | 2,073 / 780 [1,041] | 4,333 / 1,185 [3,205] |
| peak RSS (MiB) | 3,148 / 1,393 [6,777] | 3,838 / 1,296 [6,067] | 4,334 / 1,922 [10,233] | 3,016 / 1,180 [6,677] | 2,282 / 935 [2,822] | 5,787 / 1,494 [9,027] |
| completion hit % | 96 / 86 [56] | 90 / 92 [44] | 90 / 77 [65] | 100 / 100 [62] | 100 / 98 [82] | 92 / 78 [42] |
| – method / path / ident | 94 / 94 / 100 | 94 / 82 / 94 | 82 / 94 / 93 | 100 / 100 / 100 | 100 / 100 / 100 | 100 / 88 / 88 |
| completion panics | 0 [15] | 0 [4] | 0 [6] | 0 [11] | 0 [0] | 0 [10] |
| completion median / p95 (ms) | 212 / 826 vs 35 / 158 | 134 / 646 vs 25 / 247 | 186 / 453 vs 39 / 72 | 82 / 248 vs 23 / 90 | 59 / 174 vs 11 / 27 | 141 / 1,489 vs 14 / 392 |
| hover / definition present % | 98 / 98 [96] | 88 / 88 [65] | 90 / 90 [82] | 98 / 98 [92] | 100 / 100 [92] | 94 / 94 [63] |
| definition vs grep truth (n) | 2/2 vs 2/2 | 3/3 vs 3/3 | 4/5 vs 4/5 | 1/1 vs 1/1 | 6/6 vs 6/6 | 2/2 vs 1/2 |
| diagnostics per file, median (s) | 0.48 [0.27] | 0.24 [0.19] | 0.20 [0.14] | 0.19 [0.17] | 0.04 [0.03] | 0.21 [0.16] |

Readout:

- Root causes 1–4 and 6 of §1 are fixed: no variant `E0603`, no edition-2024 or `PointeeSized` errors, no
  `#[diagnostic::*]` fallout (serde: 7,922 → 107 errors), no stale-PSI panics (zero `panicked` lines in
  all twelve server logs; the `edit_roundtrip.py` reproduction reports 0 diagnostics and 0 panics),
  completion payload max 9.2 MB → 227 KiB with `isIncomplete`. Rover now beats rust-analyzer on completion hit rate
  (94.6% vs 88.6%) and on go-to-definition coverage (94.8% vs 90.2%).
- Memory is down by 40–57% at peak but still 2–3× rust-analyzer's, and RSS at ready is 35–60% *higher* than
  in Q1 (std and 2024 crates now resolve, so more is analyzed). RSS still grows after opening files
  (serde 2.3 → 3.6 GiB, clap 4.3 → 5.5 GiB between ready and end of the diagnostics pass).
- Latency and time-to-ready did not improve and probably regressed: median completion 82 → 120 ms
  (method completion 72 → 198 ms), median diagnostics per file 0.12 → 0.19 s, meaningful root-file
  diagnostics 14–53 s after start. Part of this is host noise (above), but the ratio to rust-analyzer
  did not shrink (ready: tokio 1.9× → 2.2×, clap 3.3× → 4.0×).
- Rover misses 16 of 298 completion positions (plus 2 cancelled); most are shared with rust-analyzer (macro token trees in
  serde_derive `quote!`, pattern binding sites, cfg-disabled `tracing`). Rover-specific: see Q2.3.

## Q2.2 Remaining false-positive diagnostics (399)

| # | Before → after | Files | Diagnostic | Cause |
|---|---|---|---|---|
| 1 | 12,572 → 0 | | `E0603 Item `_` is private` (variants) | fixed |
| 2 | 6,726 → **227** | 47 | `Unresolved reference` | 184 inside cfg-disabled code (tokio 116, ripgrep 47, clap 11, serde 6, rustlings 4); serde_derive 29 cascade from H; 6 `proc_macro` (K); rest serde `test_suite` (`serde_derive` derive import in a dev-dependency test, `Self::ASSOC` in an array length) and cfg'd enum variants (tokio `Handle::Disabled`) |
| 3 | 205 → 0 | | `E0277 …: PointeeSized` | fixed |
| 4 | 45 → **41** | 15 | `E0308 mismatched types` | clone/`to_owned` of `&Vec`/`&Box` (8), `Borrow<Q>` selection `&Id` vs `&str` (9), serde_derive visitor cascade from H (13), bitflags `A \| B` typed `NonZero<A>` (3), assorted (8) |
| 5 | 35 → **35** | 7 | `No such field` | cfg-disabled field initializers (tokio 31, ripgrep 4) |
| 6 | 22 → **22** | 2 | `E0603 Function `_` is private` | clap `tests/common.rs` ownership |
| 7 | 34 → **38** | 4 | parser errors | inner attributes in `match` bodies (serde_derive 37; plus 1 deliberate rustlings fixture) |
| 8 | 17 → **15** | 8 | `Use of moved value` (9), `Cannot move` (6) | `Option<&str>` / `Option<&Path>` treated as non-`Copy` |
| 9 | – → **8** | 3 | `E0277 `Option<&Path>` doesn't implement `Debug`` | `&T` impls for unsized `T` (new) |
| 10 | 4 → **4** | 1 | `E0747` | fn named like a primitive |
| 11 | 9 → **9** | 7 | `E0004` (3), `E0061` (2, cfg on call arguments), `E0463 proc_macro` (1), `E0277` trait bound (1), immutable borrow (1), uninitialized (1) | see K, D |
| – | 10 + 7 + 14 + 2 → 0 | | unused import, let chains, `Module is private`, edition-2018 `async` | fixed |

Warnings: not re-analyzed (they were minor in Q1).

Cause D (cfg-disabled code) dominates what is left: **223 of 399 errors (56%)** have their start inside a range
that rover itself reports as `Conditionally disabled code`. Reproductions are in
`rover/tools/qa/repro/` (run as in §9, with `--binary` pointing at the release binary).

**D. Errors inside cfg-disabled code** (`diagnostics/src/cfg_expr_attr.rs`, `cfg_field.rs`): still not skipped by the
annotator/inference. All of these compile with `cargo check` on Linux and give errors in rover:

```rust
pub enum Kind { A, #[cfg(windows)] W }
pub fn arm(k: &Kind) -> &'static str {
    match *k { Kind::A => "a", #[cfg(windows)] Kind::W => "w" }     // Unresolved reference: `W`
}
pub fn block(v: &[u8]) -> usize {
    #[cfg(windows)]
    { v.iter().map(|b| windows_only(b)).sum() }                     // Unresolved reference: `v`, `windows_only`, `b`
    #[cfg(not(windows))]
    { v.len() }
}
pub fn stmt(v: &[u8]) -> usize {
    #[cfg(windows)] let n = undefined_on_windows(v);                // Unresolved reference (x2)
    #[cfg(not(windows))] let n = v.len();
    n
}
#[cfg(windows)] fn imp() { use winapi_util::file; file::is_hidden(0); } // Unresolved reference: `winapi_util`, `file`
fn pair(a: u8, #[cfg(windows)] b: u8) -> u8 { a }
pub fn args(x: u8) -> u8 { pair(x, #[cfg(windows)] x) }             // E0061 takes 1 parameter but 2 were supplied
```

plus `cfg_field.rs` (`No such field` for a cfg-disabled field initializer in an enabled function). Real
occurrences: tokio `mutex.rs`/`semaphore.rs` (`resource_span`, `#[cfg(all(tokio_unstable, feature = "tracing"))]`
fields: 54 + 25 errors), `builder.rs` (`before_poll`), `task/core.rs` (cfg on call arguments → `E0061`),
`io/interest.rs` (`AIO`, `mio_add`, `#[cfg(any(target_os = "freebsd", ...))]`), ripgrep `pathutil.rs`/`walk.rs`
(`windows` modules, `winapi_util`), clap `validator.rs` (`#[cfg(not(feature = "usage"))] { ... }` block),
serde `private/ser.rs` (cfg'd match arm). Note `cargo metadata --all-features` is what rover runs, so
`cfg(not(feature = "x"))` code is disabled while `cfg(feature = "x")` is enabled, as intended; the
problem is only that disabled elements are still analyzed when the `cfg` is on an expression-level node
(arm, block, statement, field initializer, argument) or on an item that fails name resolution.
Suspected: `rover-ide` inspection/annotator framework and the `RsInferenceContext` walker
(skip nodes for which `is_cfg_enabled` is false), `rover-core` name resolution for cfg-disabled
statements/arms.

**H. Inner attributes in match bodies (unchanged)** (`diagnostics/src/match_inner_attr.rs`): serde_derive's
`match ty { #![cfg_attr(all(test, exhaustive), deny(non_exhaustive_omitted_patterns))] syn::Type::Array(ty) => ... }`
yields 37 parser errors plus ≈40 cascading `Unresolved reference` (`cfg_attr`, enum paths) and `E0308`
errors in `bound.rs`, `receiver.rs`, `attr.rs` (≈78 errors, 20% of what is left).

**G. `tests/common.rs` ownership (unchanged)** (`diagnostics/tests/it.rs`): `E0603 Function `helper` is private`
(clap: `clap_complete_nushell/tests/{nushell,completion}.rs`, 22 errors).

**I. Fn named like a primitive (unchanged)** (`diagnostics/src/fn_named_like_type.rs`, ripgrep `defs.rs`, 4 errors).

New or newly visible (the minimal reproductions run under `rover-lsp` and compile with `cargo check`):

**J1. `&Vec<T>`/`&Box<T>`/`&HashMap`/`&VecDeque` `.clone()` returns the reference**
(`diagnostics/src/copy_and_borrow.rs::dup_vec`, `clone_ref_binding.rs`, 8 errors incl. the old F):

```rust
pub fn dup_vec(x: &Vec<u8>) -> Vec<u8> { x.clone() }   // E0308 expected `Vec<u8>`, found `&Vec<u8>`
```

The same fails for `Box<T>`, `HashMap`, `VecDeque`, `.to_owned()` (ripgrep `standard.rs`), and in
`match self { E::V(b) => E::V(b.clone()) }`; `String`, `Option`, `Rc`, an owned `Vec` receiver, and
`(*x).clone()` are fine, and `need::<Vec<u8>>` for `T: Clone` is satisfied. So method probing for the
autoref step with receiver `&Vec<u8>` skips `<Vec<T, A> as Clone>::clone` (an `A: Allocator + Clone`
parameter with a default?) and settles on `<&Vec<u8> as Clone>::clone`. Suspected:
`rover-core::types::infer` method probe / `ImplLookup` candidate assembly for impls with defaulted
type parameters.

**J2. `Borrow<Q>` selection** (`diagnostics/src/borrow_q.rs`, clap `arg_matcher.rs`/`usage.rs`, 9 errors):

```rust
impl Borrow<str> for Id { ... }
impl<K: Eq, V> FlatMap<K, V> { pub fn get<Q: Eq + ?Sized>(&self, key: &Q) -> Option<&V> where K: Borrow<Q> { ... } }
pub fn by_id(map: &FlatMap<Id, u8>, id: &Id) -> Option<u8> { map.get(id).copied() }  // E0308 expected `&str`, found `&Id`
```

`Q` is inferred from the only user impl `Borrow<str> for Id` instead of from the argument; the blanket
`impl<T> Borrow<T> for T` must be a candidate too. Suspected: obligation selection with an unresolved
trait parameter in `rover-core::resolve::impl_lookup` (should defer until the argument is unified).

**J3. `&T` impls for unsized `T`** (`diagnostics/src/unsized_refs.rs`, 23 errors in ripgrep, clap, rustlings):

```rust
fn show(dir: Option<&Path>) -> String { format!("{:?}", dir) }   // E0277 `Option<&Path>` doesn't implement `Debug`
fn slice(bytes: &[u8]) -> String { format!("{:?}", bytes) }       // E0277 `&[u8]` doesn't implement `Debug`
fn take(name: Option<&str>) -> usize { 0 }
pub fn twice(name: Option<&str>) -> usize { take(name) + take(name) }  // Use of moved value
```

`&T: Debug`/`Copy` (also `Cannot move` on `self.dir` of type `Option<&str>`) is not satisfied when `T` is
`str`, `[u8]` or `Path`, though `&str` itself is accepted as `Copy` and `T: ?Sized + Debug` generics work. The sized-hierarchy
fix of Q1 root cause E is probably incomplete for `impl<T: PointeeSized> Debug/Clone/Copy for &T`.
Suspected: built-in impls for `PointeeSized`/`MetaSized` on slices, `str`, `dyn`, and structs ending in
such a field, in `rover-core::resolve::impl_lookup`.

**K. `proc_macro` crate** (`repro/proc_macro_crate`): a `[lib] proc-macro = true` crate with
`extern crate proc_macro; use proc_macro::TokenStream;` gets `E0463 Can't find crate for `proc_macro``,
`Unresolved reference: proc_macro` and `TokenStream` (serde_derive, 6 errors). Suspected:
`rover-cargo` crate graph for proc-macro targets (implicit `proc_macro` sysroot dependency).

**L. bitflags `|`** (tokio `net_unix_pipe.rs`, rustlings `watch.rs`, 3 errors): `OFlag::O_CLOEXEC | OFlag::O_NONBLOCK`
is typed with std's `impl BitOr<T> for NonZero<T>` (`expected NonZero<OFlag>, found OFlag`). Not reduced (a
hand-written `impl BitOr` is fine); the `BitOr` impls come from `bitflags!` macro expansion.

## Q2.3 Completion and go-to-definition

Rover's completion misses and definition-only misses, by cause (most positions are missed by rust-analyzer too):

| Position | Cause |
|---|---|
| serde `de/identifier.rs:333`, `tuple.rs:88`, `ser.rs:961,1040`, clap `derive/subcommand.rs:570`, `tests/builder/{conflicts,groups}.rs` (`arg!(...)`) | caret in a macro token tree (`quote!`, `arg!`); rust-analyzer misses too |
| ripgrep `pathutil.rs:71` `file::is_hidden`, tokio `semaphore.rs:537` `tracing::Span` | cfg-disabled code / optional dependency (D) |
| pattern binding sites: serde `enum_untagged.rs:128`, tokio `idle_notified_set.rs:252`, rustlings `notify_event.rs:42`, rustlings-sol `conversions4.rs:55` | identifier is a binding in a pattern (RA misses too) |
| serde_core `ser/impls.rs:310` `state.end()` | **rover-only**: trait method (`SerializeStruct::end`) brought in by a `use` *inside the function body* |
| tokio-stream `stream_fused.rs:228` `stream.is_terminated()` | **rover-only**: method on a `Chain<..>` of a generic adapter; definition also missing |
| clap `range.rs:172` `Self::raw(..)` | **rover-only**: inherent `pub(crate)` assoc fn missing after `Self::` inside a *trait impl* (see below) |
| tokio `fs/file/tests.rs:694` `poll`, `time_alt/tests.rs:173` `recv_all` | macro argument (`assert_ready_ok!`), cfg-gated type; RA misses too |
| ripgrep `tests/input.rs:131`, tokio `rt_common.rs:1169` | cancelled by a change |

Reproduction `completion/src/complete_self_assoc.rs`:

```rust
impl Range { pub(crate) fn raw(start: usize, end: usize) -> Self { Range { start, end } } }
impl From<std::ops::RangeFrom<usize>> for Range {
    fn from(range: std::ops::RangeFrom<usize>) -> Self { Self::$0(range.start, usize::MAX) }
}
```

rover offers `from` only; rust-analyzer offers `raw, into, try_from, try_into, from`. Suspected: `Self::`
path completion inside a trait impl resolves `Self` to the trait's assoc items only
(`rover-ide` `rs_common_completion_provider` / `RsPathCompletion` for `Self` in `impl Trait for Ty`).

The Q1 completion reproductions are fixed (`complete_variant`: `Auto`, `Never` now first; `complete_module`:
20 items incl. `sleep`, `spawn`; `complete_chain`: 121 items incl. `expect`/`unwrap`; `complete_bound` unchanged and correct). `complete_expr`
(`$0(x)` returning `Option<i32>`) now returns 124 items in 52 ms and includes `Some`, `None`, `Ok`, `Err`, but at
ranks 27–30: rover lists keywords and item-start tokens (`pub`, `pub(crate)`, `pub()`, `async`, `const`, `enum`,
`extern`, `fn`, `impl`, ...) in expression position before them, rust-analyzer lists `f, None, Some, Option, Err, Ok`
first. Method completion is slower than path/ident completion: median 198 ms, max 6.5 s (tokio
`tests/sync_broadcast.rs:849`, `.send`, first request after a burst of edits).

Go-to-definition: the 9 disagreements with rust-analyzer are the trait-declaration-vs-impl cases of Q1; the
only definition rust-analyzer returns and rover does not is tokio-stream `stream_fused.rs:228` (`is_terminated`).

## Q2.4 Crash signatures

None. No `panicked` line in any server log of the twelve runs (RUST_BACKTRACE=1), no stale-PSI panic in
`edit_roundtrip.py` (`src/stale_stub.rs 7 8 2`: "0 diagnostics, 0 stale-node panics"), and no process exit.
Q1's six panic families (1,346 panics) are gone.

## Q2.5 Updated prioritized problem list

Status of the Q1 list (§8): #1 variants-through-`use`, #2 edition 2024, #3 stale PSI, #4 `#[diagnostic::*]`,
#6 completion size and #8 `PointeeSized` are **fixed**; #5 memory is **improved** (peak −40…−57%) but not
solved; #7, #9–#13, #15 are **open**; #14 (borrow checker) shrank from 17 to 15 and is now explained by J3.

| # | Problem | Impact (this run) | Suspected subsystem | Evidence |
|---|---|---|---|---|
| 1 | Error inspections and inference run inside cfg-disabled code: arms, blocks, statements, field initializers, call arguments, whole disabled items (windows modules, optional deps) | 223 errors, 56% of all remaining; every tokio/ripgrep file that touches platform or optional-feature code | `rover-ide` annotator/inspection framework, `rover-core::types::infer` walker, name resolution for disabled statements/arms | §Q2.2 D, `cfg_expr_attr.rs`, `cfg_field.rs` |
| 2 | Inner attributes in `match` bodies not parsed | 37 parser errors + ≈40 cascade errors (≈20%) in serde_derive; broken highlighting for the rest of each match | `rover-syntax` match-arm-list grammar | H, `match_inner_attr.rs` |
| 3 | Method probing/impl selection with defaulted or unresolved type parameters: `&Vec/Box/HashMap .clone()`, `Borrow<Q>`, `BitOr` on bitflags | 20 errors but silent wrong types (hover, completion, goto) wherever `.clone()`/`.get()` are called on references to such types | `rover-core::types::infer` method probe, `resolve::impl_lookup` | J1, J2, L, `copy_and_borrow.rs`, `borrow_q.rs` |
| 4 | `&T` `Copy`/`Debug`/`Clone` for unsized `T` (`&str`, `&[u8]`, `&Path`) | 23 errors (move-checker, `E0277`) — any `Option<&str>` used twice | `rover-core::resolve::impl_lookup` built-in impls | J3, `unsized_refs.rs` |
| 5 | Files owned by the wrong crate (`tests/common.rs` shared via `mod common;`) | 22 `E0603` | `rover-core::crate_` file → crate mapping, `rover-cargo` target discovery | G, `tests/it.rs` |
| 6 | Time to useful diagnostics and ready: root-file diagnostics 14–53 s after start, ready 1.0–4.0× rust-analyzer (tokio 2.2×, clap 4.0×), median diagnostics per file 0.19 s, method completion median 198 ms (max 6.5 s) | slow first impression; not improved since Q1 | `rover-lsp::engine::project` loading (repeated `cargo metadata`, build-script `cargo check`), diagnostics refresh after `Loaded`, cache warm-up | §Q2.1 |
| 7 | Memory: peak 2.3–5.8 GiB (rust-analyzer 0.9–1.9 GiB); RSS at ready up 35–60% since Q1; still +0.1–1.2 GiB per project during the diagnostics pass | 2–3× rust-analyzer | `rover-db` revision GC and cache retention | §Q2.1 |
| 8 | `proc_macro` crate missing in proc-macro crates | 6 errors in serde_derive; all `TokenStream` types unknown | `rover-cargo` crate graph | K, `repro/proc_macro_crate` |
| 9 | Completion gaps: `Self::` assoc fns in trait impls, trait methods imported by a `use` inside a fn body, methods on generic-adapter results (`Chain::is_terminated`); keywords ranked above `Some`/`None`/`Ok`/`Err` | 3 rover-only misses; ranking worse than rust-analyzer | `rover-ide` completion providers, `rover-core::resolve` scoped imports | Q2.3, `complete_self_assoc.rs`, `complete_expr.rs` |
| 10 | Function named like a primitive resolves generic argument to the function | 4 `E0747` | `rover-core::resolve` namespace selection | I, `fn_named_like_type.rs` |
| 11 | Requests cancelled by background macro expansion | 2 of 306 completions | `rover-lsp` cancellation | §3 |
| 12 | Residual: `E0004` on matches over cfg-dependent enums (tokio `Handle::Disabled`), `Self::ASSOC` in array lengths (serde `test_self.rs`), `use serde_derive::{..}` of a proc-macro dev-dependency, `release.send(())` borrow error (tokio), `Use of possibly uninitialized` (clap `mangen`) | ~20 errors | not reduced | `diagnostics.json` |

Items 1–5 account for 366 of the 399 remaining errors (92%): 1: 223, 2: 78, 3 and 4: 43, 5: 22.

## Q2.6 Repeating the Q2 run

```
rover/tools/qa/run_all.sh /tmp/qa-q2                  # clones into /tmp/qa-q2, ~35 min; needs a building rover-lsp
python3 rover/tools/qa/qa.py report /tmp/qa-q2/out
python3 rover/tools/qa/diagnostics.py /tmp/qa-q2/out
cd rover/tools/qa/repro/diagnostics && python3 ../../repro.py --binary rover-lsp . src/*.rs tests/it.rs
cd rover/tools/qa/repro/completion  && python3 ../../repro.py --binary rover-lsp --expect raw . src/complete_self_assoc.rs
cd rover/tools/qa/repro/proc_macro_crate && python3 ../../repro.py --binary rover-lsp . src/lib.rs
```

New reproduction files: `repro/diagnostics/src/{cfg_expr_attr,copy_and_borrow,borrow_q,unsized_refs}.rs`
(all compile with `cargo check --all-targets`), `repro/completion/src/complete_self_assoc.rs`,
`repro/proc_macro_crate/`.

---

# Q3 final re-run (2026-12-10)

Same projects, commits (ripgrep `3e85c6c`, serde `0233d41`, tokio `b1ad429`, rustlings `e636ebe`, clap
`275db34`), seeds and sampled positions (306 positions, 19 grep-truth) as §2, same harness and flags as Q1/Q2;
`rustlings-sol` regenerated from rustlings. Server: release `rover-lsp` of worktree HEAD `653ad4a6a2` (after the
whole swarm, including RW6 completion latency and memory, R-050 default Cargo features, R-022 MIR borrow checker,
R-062/R-064/R-065 incremental/caching/hang work) against rust-analyzer 1.100.1. Nothing was fixed or patched:
unlike Q2, `cargo build --release -p rover-lsp` builds at HEAD as is. Raw aggregates:
`rover/tools/qa/results/q3-rerun/` (`summary.json`, `diagnostics.json`, `panics.txt`) and
`rover/tools/qa/results/q3-rerun/all-features/` (the supplementary run below).

Caveats:

- **Default configuration changed since Q2.** R-050 made rover enable only the `default` Cargo features of
  workspace members (Q1/Q2 enabled all of them: `cargo metadata --all-features` was reflected in `cfg(feature = ..)`).
  The headline run is the out-of-the-box configuration (so `cfg(feature = "x")` code of non-default features is
  *disabled*). To keep the comparison with Q2 meaningful the whole run was repeated with the initialization option
  `{"cargo": {"features": "all"}}` (rover only; added as `qa.py run --init-options` and `repro.py --init-options`);
  its numbers are in the last column of the tables as "all features".
- The machine was shared (load average 12–18 during the run). rust-analyzer was much faster than in Q2 this time (ready
  3.0–4.9 s vs 6.4–11.5 s), so absolute seconds are not comparable with Q2; compare ratios to rust-analyzer in the
  same run. Rover keeps persistent stdlib/macro caches in `~/.cache/rover` (R-064); the runs used a warm cache. One
  cold-cache check (`XDG_CACHE_HOME` empty, ripgrep) reached ready in 2.8 s, i.e. within the noise.
- One of the errors counted is not a false positive: rustlings'
  `tests/test_exercises/exercises/compilation_failure.rs` (deliberately broken, 1 parser error), as in Q2.
- Zero `panicked` lines in Q2; five in Q3 (all in the new MIR builder, Q3.4).

## Q3.1 Headline: before / after

| Metric | Q1 rover | Q2 rover | **Q3 rover** (default features) | Q3 rover (all features) | rust-analyzer (Q1 / Q2 / **Q3**) |
|---|---|---|---|---|---|
| Error diagnostics on 717 files that `cargo check` accepts | 19,709 | 399 | **637** (+60% vs Q2, −97% vs Q1) | 446 (+12% vs Q2) | – |
| Files with ≥1 false error | 511 / 717 (71%) | 71 (10%) | **93 (13%)** | 78 (11%) | – |
| – of which inside code rover itself marks `Conditionally disabled` | – | 223 (56%) | **443 (70%)** | 243 (54%) | – |
| Completion: expected item offered (298 positions) | 58.4% | 94.6% | **94.3%** (95.0% after retry) | 94.3% | 88.6 / 88.6 / **88.6%** |
| – method / path / ident | 55.9 / 58.8 / 60.6% | 95.1 / 93.1 / 95.7% | **95.1 / 93.1 / 94.7%** | 95.1 / 93.1 / 94.7% | 94.1 / 86.3 / 85.1% |
| Completion requests failing with a panic | 46 (15%) | 0 | **0** | 0 | 0 |
| Completion requests cancelled by a change | 2 | 2 | **2** | 2 | 0 |
| Completion latency median / p95 | 82 / 1,790 ms | 120 / 537 ms | **37 / 125 ms** | 38 / 139 ms | 16 / 72 → 21 / 129 → **14 / 76 ms** |
| – method median / p90 / max | 72 ms / – / – | 198 / 402 / 6,515 ms | **56 / 113 / 442 ms** | – | Q3: 17 / 40 / 387 ms |
| – path median / p90 / max | 46 ms / – / – | 82 / 297 / 1,708 ms | **24 / 70 / 148 ms** | – | Q3: 10 / 34 / 201 ms |
| – ident median / p90 / max | 705 ms / 2.0 s / 3.2 s | 107 / 265 / 1,644 ms | **30 / 93 / 496 ms** | – | Q3: 18 / 59 / 420 ms |
| Completion items median (ident Q1: 7,680) | – | 92 | **96** | – | 59 |
| Completion payload median / largest | 4.7 MB (ident) / 9,212 KiB | 37 / 227 KiB | **40 / 227 KiB** | – | 57 / 438 KiB |
| Go-to-definition: a target returned (306 positions) | 81.7% | 94.8% | **94.4%** | 94.8% | 90.2 / 90.2 / **90.2%** |
| Hover present | 81.7% | 94.8% (1 `<unknown>`) | **94.4%** (1 `<unknown>`) | – | 91.5% |
| Definition agrees with rust-analyzer where both answer | 229 / 236 (97.0%) | 266 / 275 (96.7%) | **266 / 275 (96.7%)** | – | – |
| Definitions only rust-analyzer returns / only rover returns | 40 / 14 | 1 / 15 | **1 / 14** | – | |
| Definition vs grep truth (19 positions) | 18 / 19 | 18 / 19 | **18 / 19** | – | 17 / 19 |
| Completion: only rover hits / only rust-analyzer hits | 18 / 108 | 22 / 4 | **22 / 5** | – | |
| Peak RSS, largest project | 10.2 GiB (tokio) | 5.7 GiB (clap) | **5.3 GiB (clap)** | 5.3 GiB (clap) | 1.9 / 1.9 / **1.9 GiB** (tokio) |
| Peak RSS, tokio | 10.2 GiB | 4.2 GiB | **3.9 GiB** | 3.9 GiB | 1.9 GiB |
| Server crashes | 0 | 0 | **0** | 0 | 0 |
| Panics logged (any) | 1,346 | 0 | **5** (MIR builder, 2 families) | 5 | 0 |
| – stale-PSI panics (`does not exist in the current file version`) | 1,346 | 0 | **0** | 0 | |
| Rover diagnostics per file, median | 0.12 s | 0.19 s | **0.067 s** | 0.07 s | – |
| Hover median latency | – | 6 ms | **3 ms** | – | 10 ms |

Per project (`rover / rust-analyzer`; Q2 values in brackets, Q1 in braces where the metric exists):

| | ripgrep | serde | tokio | rustlings | rustlings-sol | clap |
|---|---|---|---|---|---|---|
| rover error diagnostics, default features | 119 [73] {3,405} | 110 [107] {7,922} | 185 [156] {2,251} | 10 [10] {525} | 0 [0] {133} | 213 [53] {5,473} |
| – all features | 80 | 101 | 182 | 10 | 0 | 73 |
| files with ≥1 error (default / all features) | 25 / 24 of 102 [18] | 12 / 12 of 89 [13] | 27 / 24 of 200 [24] | 6 / 6 of 31 [6] | 0 of 95 [0] | 23 / 12 of 200 [10] |
| ready (s) | 5.4 / 3.0 [14.3 / 11.5] | 1.8 / 2.9 [10.3 / 7.9] | 7.1 / 4.9 [24.3 / 11.0] | 3.3 / 3.2 [8.1 / 8.2] | 1.5 / 2.8 [7.0 / 6.4] | 19.3 / 3.6 [26.7 / 6.6] |
| root-file diagnostics after ready (s) | 10.4 [27.3] | 6.3 [20.3] | 13.5 [53.1] | 8.1 [14.8] | 5.5 [13.8] | 25.2 [34.0] |
| first diagnostics (s) | 0.13 [0.73] | 0.06 [0.12] | 0.10 [0.27] | 0.06 [0.12] | 0.02 [0.02] | 0.04 [0.07] |
| RSS at ready (MiB) | 2,378 / 1,048 [2,588] | 2,087 / 913 [2,332] | 3,405 / 1,457 [3,878] | 2,696 / 954 [2,872] | 1,992 / 778 [2,073] | 4,357 / 1,188 [4,333] |
| RSS after the diagnostics pass (MiB) | 2,777 [2,971] | 3,075 [3,584] | 3,801 [4,188] | 2,787 [2,969] | 2,081 [2,258] | 5,159 [5,484] |
| peak RSS (MiB) | 2,903 / 1,389 [3,148 / 1,393] | 3,333 / 1,294 [3,838 / 1,296] | 3,964 / 1,920 [4,334 / 1,922] | 2,827 / 1,168 [3,016 / 1,180] | 2,105 / 925 [2,282 / 935] | 5,391 / 1,492 [5,787 / 1,494] |
| completion hit % | 96 / 86 [96] | 88 / 92 [90] | 89.6 / 77.1 [90] | 100 / 100 [100] | 100 / 98 [100] | 92 / 78 [92] |
| – method / path / ident | 94 / 94 / 100 | 94 / 82 / 88 | 82 / 94 / 93 | 100 / 100 / 100 | 100 / 100 / 100 | 100 / 88 / 88 |
| completion median / p95 (ms) | 30 / 90 vs 18 / 62 [212 / 826] | 41 / 157 vs 17 / 175 [134 / 646] | 63 / 148 vs 27 / 54 [186 / 453] | 29 / 112 vs 13 / 71 [82 / 248] | 18 / 49 vs 10 / 19 [59 / 174] | 63 / 442 vs 13 / 386 [141 / 1,489] |
| largest completion payload (KiB) | 160 | 122 | 227 | 144 | 116 | 136 |
| hover / definition present % | 96 / 96 [98] | 88 / 88 [88] | 90 / 90 [90] | 98 / 98 [98] | 100 / 100 [100] | 94 / 94 [94] |
| diagnostics per file, median (s) | 0.12 [0.48] | 0.10 [0.24] | 0.07 [0.20] | 0.09 [0.19] | 0.02 [0.04] | 0.08 [0.21] |

Readout:

- **Performance and memory improved clearly (RW6 and the caching work):** completion median 120 → 37 ms
  (method 198 → 56 ms, p95 537 → 125 ms, worst case 6.5 s → 0.5 s), median diagnostics per file 0.19 → 0.07 s, time to
  ready 0.5–1.8× rust-analyzer on five of six projects (Q2: 1.0–2.2× on the same five), root-file diagnostics
  after ready 5–25 s (Q2: 14–53 s). Peak RSS is down another 6–13% (clap 5.8 → 5.4 GiB, serde 3.8 → 3.3 GiB, tokio
  4.3 → 4.0 GiB; Q1: 10.2 GiB on tokio), but still **2.1–3.6× rust-analyzer's** (clap 3.6×, serde 2.6×,
  rustlings 2.4×, sol 2.3×, tokio 2.1×, ripgrep 2.1×), and rover still grows during the diagnostics pass
  (serde 2.1 → 3.1 GiB, clap 4.4 → 5.2 GiB, tokio 3.4 → 3.8 GiB).
- **clap is the outlier for load time:** 19.3 s to ready vs rust-analyzer's 3.6 s (5.4×; Q2 4.0×), and 25 s until the
  root file's diagnostics reflect the loaded project.
- **Completion and navigation quality is flat vs Q2:** hit rate 94.3% (Q2 94.6%: one more miss, serde `end`/clap `raw`
  class), goto 94.4%, identical agreement with rust-analyzer. Both still beat rust-analyzer (88.6% / 90.2%).
- **False errors went up vs Q2 (399 → 637, +60%)**, entirely because of problem 1 below: the default is now "only
  default Cargo features", so more code is disabled, and error inspections still run in disabled code. With all
  features the run is at 446 (+47 vs Q2), mostly doc-test and borrow-checker diagnostics that Q2 did not itemize (Q3.2). Rover
  is still clean on rustlings-sol (0 errors on 95 files) and rustlings (10).

## Q3.2 Remaining false-positive diagnostics (637; 446 with all features)

Grouped by diagnostic (`results/q3-rerun/diagnostics.json`; "all feat." in the last column):

| # | Q2 → Q3 | all feat. | Files | Diagnostic | Cause |
|---|---|---|---|---|---|
| 1 | 227 → **467** | 268 | 64 | `Unresolved reference` | 402 inside cfg-disabled ranges (by project, all `Unresolved`: clap 182, tokio 144, ripgrep 86, serde 51, rustlings 4; mostly code gated on non-default features: clap `unstable-shell-tests`/`unstable-ext`/`env`, ripgrep `pcre2`, plus windows/`tracing`/`tokio_unstable` as before), 26 in doc comments (below), 39 elsewhere (serde_derive cascade of H, serde `test_suite`, clap `CompleteEnv`, tokio `Self` in disabled impls) |
| 2 | 41 → **51** | 50 | 23 | `E0308 mismatched types` | (counts approximate) `.clone()`/`.to_owned()` of `&Vec`/`&Box` 8 (J1), `Borrow<Q>` `&Id` vs `&str` 9 (J2), serde_derive visitors cascade of H 15, serde `at_most_one` `Option<Option<..>>` 4, serde `Impossible<..>` 2, bitflags `\|` 3 (L), doc-test `# Ok::<(), Box<dyn Error>>(())` 9 (new, Q3.2 D1) |
| 3 | 35 → **35** | 35 | 7 | `No such field` | cfg-disabled field initializers (tokio 31, ripgrep 4) |
| 4 | 22 → **18** | 22 | 1 | `E0603 Function `_` is private` | clap `tests/common.rs` (G); 4 fewer in the default run because the tests using it are in disabled code |
| 5 | 38 → **38** | 38 | 5 | parser errors | inner attributes in `match` bodies (serde_derive 37 + 1 deliberate rustlings fixture) |
| 6 | 15 → **7** | 7 | 4 | `Cannot move` (6), `Use of moved value` (1) | `Option<&Path>`/`Option<&str>` not `Copy` (J3) |
| 7 | 8 → **5** | 8 | 1 | `E0277 `Option<&Path>` doesn't implement `Debug`` | `&T: Debug` for unsized `T` (J3) |
| 8 | 4 → **4** | 4 | 1 | `E0747` | fn named like a primitive (I) |
| 9 | – → **3** | 0 | 3 | `E0277 the trait bound `_` is not satisfied` | `X: Display`/`Stream`/`PartialEq` unsatisfied for impls that sit in a **module disabled by cfg** (tokio-stream wrappers, tokio `trace::symbol`): items of disabled files are analyzed without their sibling impls |
| 10 | – → **3** | 3 | 2 | `E0004 Match must be exhaustive` | matches over cfg-dependent enums (tokio `Handle::inner`), rustlings `crossterm::Event` |
| 11 | – → **2** | 2 | 2 | `E0061` | cfg on call arguments (tokio `task/core.rs`) |
| 12 | – → **3** | 3 | 2 | `Use of moved value` + `Use of possibly uninitialized variable` (clap `mangen`), `Cannot borrow immutable local` (tokio `release.send(())`) | destructuring assignment, new (D2 below); the tokio one is not reduced |
| 13 | – → **1** | 0 | 1 | `E0046 Not all trait items implemented` (28 missing) | serde_core `NeverDeserializer` `impl` in a `cfg(feature = "unstable")` item: `forward_to_deserialize_any!` is not expanded in disabled code |

The Q2 classification by *start inside a range rover marks as `Conditionally disabled code`* gives **443 of 637 (70%)** now
(Q2: 223 of 399) and **243 of 446** with all features. Per project (default features): clap 183, tokio 150, ripgrep 90,
serde 16, rustlings 4. The additional ≈ 200 vs all features are code gated on non-default features
(`unstable-*`, `env`, `pcre2`, `sync`, ...). Another 30 errors are in `///`/`//!` doc comments outside such ranges
(58 in total, 50 with all features).

Cause analysis of what is new since Q2:

**D0 (amplified). Error inspections still run inside cfg-disabled code.** Unchanged defect, bigger exposure
since R-050. Minimal reproduction `rover/tools/qa/repro/q3` (`src/features.rs`, `src/gated.rs`; compiles clean with
`cargo check --all-targets` and `--all-features`):

```rust
// Cargo.toml: [features] extra = []      src/lib.rs: #[cfg(feature = "extra")] pub mod gated;
pub fn value() -> u8 {
    #[cfg(feature = "extra")]
    { extra() }                          // Unresolved reference: `extra` (default features)
    #[cfg(not(feature = "extra"))]
    { 0 }
}
// gated.rs (a whole file behind the cfg)
impl fmt::Display for Lagged { .. }
impl std::error::Error for Lagged {}     // E0277 the trait bound `Lagged: Display` is not satisfied
```

`repro.py --binary rover-lsp --init-options '{"cargo":{"features":"all"}}' . src/gated.rs` gives 0 diagnostics.
The disabled file's `impl Display` is not part of the def map, but the file is still checked; the three tokio
`E0277` (group 9: tokio-stream wrappers, `trace::symbol`) and the serde `E0046` (group 13) are this. Suspected: same as Q2 D (`rover-ide` annotator and
inference walker skipping cfg-disabled items, now including files that are `mod`-declared behind a cfg).

**D1. Doc-test injection reports errors the compiler never sees (26 in tokio, 28 in clap (20 with all features), 4 + 5 in ripgrep).**
Three distinct causes, all in `src/doctest.rs` of the repro:

```rust
/// ```
/// let n = open("a");
/// # Ok::<(), Box<dyn std::error::Error>>(())    // E0308 expected `()`, found `Result<(), <unknown>>`
/// ```
pub fn open(_name: &str) -> u32 { 1 }

/// ```
/// # #[cfg(unix)] {                              // whole block "Conditionally disabled code" on Linux
/// let s = OsString::from_vec(vec![b'H', b'i']);
/// let mut itr = s.as_encoded_bytes().iter();    // Unresolved reference: `s`, `itr`, `Some`
/// # }
/// ```
pub fn raw() {}
```

(a) The trailing `Ok::<(), E>(())` hidden line makes the injected `main` return `()`; rustdoc wraps the body in
`fn main() -> Result<(), E>` when it sees it (9 errors, ripgrep). (b) `# #[cfg(unix)] {` is evaluated with a cfg set
that lacks `unix` (the same `cfg(unix)` in ordinary code is enabled), so the block is marked disabled while the
statements around it are analyzed as enabled (16 in clap `arg_matches.rs`, `get_raw`). (c) Doc comments of
cfg-disabled items (tokio `cfg_unstable!` enum variants, `UnhandledPanic`) are still injected and checked (26 in
`runtime/builder.rs`). Suspected: `rover-ide` `rs_doctest_injection*` (wrapper generation, cfg set of the injected
file, ownership of the doc by a disabled item).

**D2. Destructuring assignment in a loop** (R-022; `src/destructuring_assign.rs`, clap `clap_mangen/src/lib.rs:273`):

```rust
pub fn split(mut rest: Vec<u8>, keys: &[u8]) -> usize {
    let mut total = 0;
    for k in keys {
        let evens;
        (evens, rest) = rest.into_iter().partition::<Vec<u8>, _>(|&a| a == *k);
        // Use of moved value / Use of possibly uninitialized variable
        total += evens.len();
    }
    total
}
```

`rest` is re-assigned by the same statement that moves it, and `evens` is initialized by the tuple pattern; neither is
recognized. Suspected: `rover-core::mir` lowering of an assignment with a tuple/destructuring left-hand side.

Unchanged from Q2 (same reductions): H inner attributes in match bodies (`match_inner_attr.rs`, 83 errors
in serde_derive = 13% of all), G `tests/common.rs`, I fn named like a
primitive, J1 `&Vec`/`&Box` `.clone()` (`copy_and_borrow.rs`, `clone_ref_binding.rs`), J2 `Borrow<Q>` (`borrow_q.rs`),
J3 `&T` for unsized `T` (`unsized_refs.rs`), L bitflags `|`. Fixed since Q2: K, `proc_macro` crate
(`repro/proc_macro_crate`: 0 diagnostics; serde_derive has no `proc_macro` error left).

## Q3.3 Completion and go-to-definition

Rover misses 17 scored completion positions (Q2: 16) plus 2 cancelled by a change (ripgrep `tests/input.rs:130`, serde
`test_enum_untagged.rs:300`; rust-analyzer finds both). 14 of the misses are shared with rust-analyzer: macro token trees
(serde_derive `quote!` ×4, clap `arg!` ×2), cfg-disabled code or optional dependencies (ripgrep `pathutil.rs` `is_hidden`,
tokio `semaphore.rs` `Span`), cfg-gated types (tokio `time_alt/tests.rs`, `fs/file/tests.rs`); pattern binding sites
(serde `enum_untagged.rs`, tokio `idle_notified_set.rs`, rustlings `notify_event.rs`, rustlings-sol `conversions4.rs`) are
excluded from the score for both servers.
Rover-only misses (rust-analyzer finds the item) are the same three as in Q2:

| Position | Cause |
|---|---|
| serde `serde_core/src/ser/impls.rs:309` `state.end()` | trait method brought in by a `use` *inside the function body* |
| tokio `tokio-stream/tests/stream_fused.rs:227` `is_terminated` (also the only definition rover lacks) | method on a `Chain<..>` of generic adapters |
| clap `builder/range.rs:171` `Self::raw(..)` | inherent `pub(crate)` fn after `Self::` inside `impl Trait for Ty` (only `from` offered) |

All Q2 completion reproductions are unchanged (`complete_self_assoc.rs`: `from` only; `complete_expr.rs`: `Some`/`None`/`Ok`
at ranks 30/28/29 behind `pub`, `pub(crate)`, `async`, `const`, `enum`, `extern`, `fn`, ...; but now 124 items in 7 ms instead
of 52 ms). Go-to-definition: the 9 disagreements with rust-analyzer are the same trait-declaration-vs-impl cases.

## Q3.4 Crash signatures

No process exit, no stale-PSI panic (`edit_roundtrip.py src/stale_stub.rs 7 8 2`: 0 diagnostics, 0 panics). New: 5 panics
in the MIR builder, in 2 families, caught per inspection (the borrow-check result of the affected function is lost; no error is
reported to the user). Found by opening each tokio/ripgrep file in turn
(`ripgrep crates/searcher/src/lines.rs`, tokio `tokio-util/src/time/delay_queue.rs`, `tokio/src/sync/broadcast.rs`);
they reproduce on every open of such a file.

| Count | Location | Message | Trigger |
|---|---|---|---|
| 3 | `rover-core/src/mir/schemas/mir_place.rs:73` (`projection_ty`) ← `MirPlace::ty_from` ← `MirBuilder::consume_by_copy_or_move` | `deref projection of non-dereferenceable ty` | a Copy field read through an overloaded `Deref` used as a call argument: `take(arc.rx)`, `take(guard.rx)` |
| 2 | `mir_place.rs:80` (same path) | `index projection of non-indexable ty` | a Copy field of an element of an overloaded `Index`: `take(vec[0].a)` (ripgrep `lines.rs` `loc(t, lines[0].start, lines[0].end)`, `lines: Vec<Range<usize>>`) |

Minimal reproductions (`repro/q3/src/mir_deref.rs`, `mir_index.rs`; both compile; run with `RUST_BACKTRACE=1`
and read the stderr log of `repro.py`):

```rust
fn take(a: usize) -> usize { a }
pub struct Tail { pub rx: usize }
pub fn shared(a: std::sync::Arc<Tail>) -> usize { take(a.rx) }   // panic: deref projection of non-dereferenceable ty
pub struct P { pub a: usize }
pub fn first(v: Vec<P>) -> usize { take(v[0].a) }                 // panic: index projection of non-indexable ty
```

`take(v[0].a)` on a slice `&[P]` and `take((*b).rx)` on a `Box` are fine: only places whose projection goes through an
overloaded `Deref`/`Index` (`Arc`, `MutexGuard`, `Vec`) panic. Suspected: `MirBuilder::consume_by_copy_or_move`
building the place type from the unadjusted base type (no adjustment to the overloaded-deref result).

## Q3.5 Updated prioritized problem list

Status of the Q2 list (§Q2.5): #6 time-to-useful-diagnostics/latency is **much improved** (completion p95 537 → 125 ms,
diagnostics per file 0.19 → 0.07 s, ready ≤1.8× rust-analyzer except clap); #7 memory **slightly improved** (−6…−13%) but
still 2.1–3.6× rust-analyzer; #8 `proc_macro` crate **fixed**; #1–#5, #9–#12 are **open**; two new problems appeared (cfg
doc-test injection and MIR panics/borrowck).

| # | Problem | Impact (this run) | Suspected subsystem | Evidence |
|---|---|---|---|---|
| 1 | Error inspections, inference and doc-test injection run inside cfg-disabled code: arms, blocks, statements, field initializers, call arguments, whole disabled items and **whole `mod` files behind a cfg**; with the new default-features-only mode, large amounts of feature-gated code are disabled | **443 of 637 errors (70%)**; 243 of 446 with all features; every clap/tokio/ripgrep file that touches optional features | `rover-ide` annotator/inspection framework, `rover-core::types::infer` walker, name resolution for disabled elements, `rs_doctest_injection*` | §Q2.2 D, Q3.2 D0, `repro/diagnostics/src/cfg_*.rs`, `repro/q3/src/{features,gated}.rs` |
| 2 | Inner attributes in `match` bodies not parsed | 83 errors (parser + cascade, 13%) in serde_derive; broken highlighting for the rest of each match | `rover-syntax` match-arm-list grammar | §Q2.2 H, `match_inner_attr.rs` |
| 3 | Method probing / impl selection with defaulted or unresolved type parameters: `&Vec`/`&Box` `.clone()`, `Borrow<Q>`, bitflags `\|`, `Option<Option<..>>` from generic `at_most_one` | ≈26 errors, silent wrong types elsewhere | `rover-core::types::infer` method probe, `resolve::impl_lookup` | J1, J2, L, `copy_and_borrow.rs`, `borrow_q.rs` |
| 4 | Doc-test injection: hidden `# Ok::<(), E>(())` return, `# #[cfg(unix)] {` evaluated with a cfg set lacking `unix`, docs of cfg-disabled items | 58 errors in doc comments (30 outside disabled ranges); new in the Q3 itemization | `rover-ide` doctest injection contributor | Q3.2 D1, `repro/q3/src/doctest.rs` |
| 5 | MIR builder panics on Copy field reads through overloaded `Deref`/`Index` used as call arguments (`f(arc.x)`, `f(v[i].x)`) | 5 panics; the borrow-check result of the affected function is silently lost (these are very common code shapes) | `rover-core::mir::mir_builder` (`consume_by_copy_or_move`), `mir_place` | Q3.4, `repro/q3/src/mir_{deref,index}.rs` |
| 6 | `&T` `Copy`/`Debug` for unsized `T` (`Option<&Path>`, `Option<&str>`) and move-checker false positives (incl. destructuring assignment of a moved local in a loop) | 13 + 2 errors | `rover-core::resolve::impl_lookup`, `rover-core::mir` assignment lowering | J3, `unsized_refs.rs`, Q3.2 D2 |
| 7 | Files owned by the wrong crate (`tests/common.rs`) | 18–22 `E0603` | `rover-core::crate_`, `rover-cargo` target discovery | G, `tests/it.rs` |
| 8 | Memory: peak 2.1–5.4 GiB (rust-analyzer 0.9–1.9 GiB, 2.1–3.6×); RSS keeps growing after ready (+0.1–1.0 GiB during the diagnostics pass) | an editor session on a mid-size workspace costs 3–5 GiB | `rover-db` revision GC and cache retention | §Q3.1 |
| 9 | Load time of macro-heavy workspaces: clap ready 19.3 s vs 3.6 s (5.4×), root-file diagnostics 25 s after start | slow first impression on clap-like crates only; other projects ≤1.8× | `rover-lsp::engine::project` loading, def-map construction with many macros | §Q3.1 |
| 10 | Completion gaps and ranking: `Self::` assoc fns in trait impls, trait methods imported by a fn-body `use`, `Chain::is_terminated`; keywords ranked above `Some`/`None`/`Ok`/`Err` | 3 rover-only misses; ranking worse than rust-analyzer | `rover-ide` completion providers, `rover-core::resolve` scoped imports | Q3.3, `complete_self_assoc.rs`, `complete_expr.rs` |
| 11 | Function named like a primitive resolves generic argument to the function | 4 `E0747` | `rover-core::resolve` namespace selection | I, `fn_named_like_type.rs` |
| 12 | Requests cancelled by background macro expansion | 2 of 306 completions | `rover-lsp` cancellation | §3 |
| 13 | Residual, not reduced: `E0004` on cfg-dependent enums, `Self::ASSOC` in array lengths (serde `test_self.rs`), `use serde_derive::..` of a proc-macro dev-dependency, tokio `release.send(())` borrow error | ≈10 errors | not reduced | `diagnostics.json` |

Items 1–4 account for roughly 85% of the 637 errors (1: 443, incl. most doc-test errors in disabled items; 2: 83; 3: ≈26;
4: ≈30 outside disabled ranges; the groups overlap slightly). Fixing 1 alone brings the run to roughly 190 errors, i.e. below Q2.

## Q3.6 Repeating the Q3 run

```
rover/tools/qa/run_all.sh /tmp/qa-q3                  # clones, builds, runs everything, ~25 min
python3 rover/tools/qa/qa.py run --server rover --binary /tmp/qa-q3/rover-lsp --project NAME --name NAME \
    --entry FILE --positions /tmp/qa-q3/out/NAME.positions.json --log-dir DIR --out OUT.json --diagnostics \
    --init-options '{"cargo":{"features":"all"}}'      # the all-features variant (rover only)
cd rover/tools/qa/repro/q3 && python3 ../../repro.py --binary rover-lsp . src/*.rs
cd rover/tools/qa/repro/q3 && RUST_BACKTRACE=1 python3 ../../repro.py --binary rover-lsp . src/mir_deref.rs src/mir_index.rs
```

New reproduction crate: `repro/q3` (`src/{cfg_unix,features,gated,doctest,destructuring_assign,mir_deref,mir_index}.rs`; the crate
has the features `extra` and `unstable`, and compiles with `cargo check --all-targets [--all-features]` and
`cargo test --doc`). `cfg_unix.rs` is a control: `cfg(unix)` is enabled in ordinary code and only wrong inside doc tests.

# Scoreboard v1 (2026-12-11)

A reproducible head-to-head benchmark of `rover-lsp` and rust-analyzer, meant to be rerun after every performance or
quality change. Entry point: `rover/tools/bench/scoreboard.sh [--quick]`. Results of this run:
`rover/tools/bench/results/2026-12-11.{json,md}` (full) and `2026-12-11-quick.{json,md}`; the markdown file has the
complete per-project table with a winner per metric.

Setup: release `rover-lsp` of worktree HEAD `36ba54b695` (no engine change since `da05db305e`)
against rust-analyzer 1.100.1, both with default settings (rust-analyzer `checkOnSave: false`, rover without its
external linter), glibc malloc defaults. Projects and commits as in §2: ripgrep, serde, tokio, clap, rustlings-sol.
The host was idle (load average 0.5–4 during the run, 96 CPUs). Full run: 45 min; `--quick` (ripgrep + serde, fewer
samples): 9.5 min including the one-time `cargo check` and planning, less when the plans are cached.

## SB1.1 Method

`scoreboard.sh` clones the projects into `/tmp/qa` if missing (at the §2 commits), runs `cargo check` once per project,
builds `rover-lsp --release`, then per project runs `bench.py prepare` (a cached plan in
`/tmp/qa/bench-{full,quick}/NAME.plan.json`; `--replan` recomputes it) and `bench.py run` for rover and then
rust-analyzer, never concurrently. `report.py` turns the raw runs into the JSON/markdown scoreboard.

- **Plan** (seeded, identical for both servers): the `qa.py sample` positions (17 per category in full, 5 in quick) with
  grep truth; 15 reference targets (definitions with a unique name of ≥4 characters, grep count ≤300); 10 type names for
  workspace symbol search; the precision file set (up to 150 files that `cargo check` compiled, from its dep-info);
  a string literal in the largest source file as edit site; seeded errors (below).
- **Client**: Zed-like capabilities. Diagnostics are obtained the way Zed gets them: pulled
  (`textDocument/diagnostic`) from servers that advertise it (rust-analyzer), pushed otherwise (rover). Latency of a push
  is the time from the change to the first `publishDiagnostics` carrying that document version.
- **Startup**: first diagnostics of the crate root; ready = first `experimental/serverStatus` with `quiescent: true`
  (rover: after `Loaded N Cargo project(s)`); diagnostics of the loaded project = first root-file diagnostics after ready;
  CPU = user+system of the server's process tree (incl. reaped children, e.g. `cargo metadata`, build scripts,
  proc-macro server) until ready.
- **Memory**: RSS of the process tree (the server plus long-lived helpers such as rust-analyzer's proc-macro server)
  sampled every 0.25 s; steady state after opening every file of the plan (each one waits for its diagnostics); growth
  over 200 one-character insert/delete edits inside a string literal of the largest file.
- **Latency**: after the steady-state measurement, at most 8 documents stay open (LRU, like editor tabs).
  Document symbols, semantic tokens (full) and inlay hints (whole file) on the first 40 plan files; hover,
  go-to-definition and signature help (method calls) at the sample positions; find references at the reference targets;
  workspace symbol per type name; completion as in Q1 (identifier deleted, then its first character typed);
  edit-to-diagnostics sampled every 10th of the 200 edits and after each seeded error.
- **Quality**: completion recall (expected item offered with an empty prefix), ranking with one character typed (items
  filtered by the prefix and ordered by `sortText` as a client does: top-1, top-5, MRR); go-to-definition present,
  accuracy vs grep truth, agreement; hover with a code block and no `{unknown}`; signature help present; references:
  count vs grep count of the word in the workspace (recall, exact) and agreement between servers; workspace symbol
  finds the definition; false errors per 1k lines and files with a false error on the precision set; seeded errors:
  five statements inserted after a `fn ... {` line of a lib/bin source file, each validated by `cargo check` to produce
  the expected code at that line (`let _seed: u32 = "seed";` E0308, `let _seed = seed_undefined_value;` E0425,
  `core::mem::drop(1u8, 2u8);` E0061, `Range::<u32> { start: 0 }` E0063, `let r = &v; v.fill(1); r.len()` E0502;
  2 sites per kind and project). "Right range" = an error-severity diagnostic overlapping the inserted statement;
  "rustc span" = overlapping rustc's primary span. Panics are counted from the server's stderr.
- **Winner** per metric: lower/higher is better as appropriate; tie within 5% or an absolute tolerance (50 ms for
  startup, 2 ms for latencies, 20 MiB, 1 point for rates). Aggregates: geometric mean over projects for startup and memory,
  pooled samples for latencies and rates. With 15 samples per project, p95 of references and workspace symbols equals the max.

## SB1.2 Results (aggregate over the five projects)

Wins: rover 16, rust-analyzer 28, ties 14.

| Metric | rover | rust-analyzer | rover / RA |
|---|---:|---:|---:|
| time to first diagnostics | 0.06 s | 0.03 s | tie (both < 0.15 s) |
| time to ready | 3.79 s | 3.27 s | 1.16× |
| time to diagnostics of the loaded project | 8.82 s | 3.63 s | 2.43× |
| CPU time until ready | 9.11 s | 6.40 s | 1.42× |
| peak RSS | 4,346 MiB | 1,983 MiB | 2.19× |
| RSS after opening all sampled files | 3,768 MiB | 1,468 MiB | 2.57× |
| RSS growth after 200 edits | +16 MiB | +16 MiB | tie |
| completion p50 / p95 / max | 200 / 496 / 1,372 ms | 38 / 169 / 651 ms | 5.3× / 2.9× / 2.1× |
| hover p50 / p95 / max | 1.0 / 2.6 / 5.8 ms | 1.1 / 1.9 / 107 ms | tie / tie / **rover** |
| go-to-definition p50 / p95 / max | 0.9 / 1.1 / 2.4 ms | 0.9 / 1.1 / 1.5 ms | tie |
| find references p50 / p95 / max | 1.2 / 21.6 / 5,368 ms | 1.0 / 12.6 / 176 ms | tie / 1.7× / 30.5× |
| document symbols p50 / p95 / max | 1.9 / 12.0 / 114 ms | 1.6 / 5.6 / 15.6 ms | tie / 2.1× / 7.3× |
| workspace symbol p50 / p95 / max | 9.8 / 36.6 / 48 ms | 2.6 / 237 / 508 ms | 3.8× / **0.15×** / **0.09×** |
| semantic tokens (full) p50 / p95 / max | 43 / 529 / 1,408 ms | 6.8 / 64 / 147 ms | 6.3× / 8.3× / 9.6× |
| inlay hints p50 / p95 / max | 6.5 / 46 / 83 ms | 3.9 / 33 / 89 ms | 1.7× / 1.4× / **0.94×** |
| signature help p50 / p95 / max | 0.8 / 1.0 / 1.1 ms | 0.9 / 1.1 / 1.3 ms | tie |
| edit-to-diagnostics, 1-char edit in the largest file p50 / p95 / max | 3,092 / 3,607 / 3,685 ms | 31 / 107 / 109 ms | **99.7×** / 33.8× / 33.7× |
| edit-to-diagnostics after a seeded error p50 / p95 / max | 667 / 3,460 / 5,596 ms | 22 / 129 / 246 ms | 30.6× / 26.7× / 22.8× |
| request errors (completions cancelled by a background change) | 6 | 0 | |
| completion recall (248 positions) | **93.1%** | 86.3% | +6.8 pts |
| completion top-1 / top-5 / MRR (1 char typed) | **58.1% / 84.7% / 0.70** | 56.5% / 81.9% / 0.67 | +1.6 / +2.8 pts |
| go-to-definition present (255) / vs grep truth (18) | **93.7% / 94.4%** | 88.6% / 88.9% | +5.1 / +5.5 pts |
| hover shows a type | **93.3%** | 89.8% | +3.5 pts |
| signature help present (85 calls) | 92.9% | 92.9% | tie |
| references recall / exact count (75 symbols) | **96.9% / 94.7%** | 94.2% / 90.7% | +2.7 / +4.0 pts |
| workspace symbol finds the definition (50) | **98.0%** | 90.0% | +8 pts |
| false errors per 1k lines (182k lines, 583 files) | 3.58 (653 errors) | 0.00 | |
| files with a false error | 14.6% | 0.0% | +14.6 pts |
| seeded errors at the right range / at rustc's span (50) | **76% / 56%** | 60% / 40% | +16 pts |
| panics logged | 277 | 0 | |
| crashes | 0 | 0 | |

Agreement: go-to-definition targets agree on 96.0% of the 225 positions both servers answer; reference counts agree
on 92.0% of 75 symbols. Seeded errors by kind (rover / rust-analyzer, of 10): type mismatch 10/10, unresolved name 8/0
(rust-analyzer reports nothing for it with default settings), wrong argument count 10/10 (neither overlaps rustc's
primary span, the callee path), missing field 10/10, borrow error (E0502) **0/0**.

Per project, the notable differences (rover / rust-analyzer):

| | ripgrep | serde | tokio | clap | rustlings-sol |
|---|---|---|---|---|---|
| ready (s) | **1.7** / 3.0 | **2.4** / 2.9 | 6.4 / 4.7 | 20.3 / 3.4 | **1.5** / 2.7 |
| diagnostics of the loaded project (s) | 5.8 / 3.7 | 6.2 / 2.9 | 12.8 / 5.8 | 25.3 / 3.7 | 4.7 / 2.7 |
| CPU until ready (s) | **5.3** / 5.7 | **5.1** / 5.7 | 13.3 / 10.1 | 46.3 / 7.4 | **3.8** / 4.4 |
| peak RSS (MiB) | 3,111 / 1,990 | 5,969 / 2,148 | 6,302 / 2,755 | 6,165 / 2,328 | 2,150 / 1,118 |
| edit-to-diagnostics p50 (ms), edit-site file size | 3,092 / 106 (8,154 lines) | 3,511 / 65 (3,499) | 1,390 / 28 (2,359) | 3,265 / 31 (5,293) | 89 / 9 (169) |
| semantic tokens p95 (ms) | 529 / 46 | 1,300 / 111 | 274 / 54 | 800 / 129 | 18 / 4 |
| completion p50 (ms) | 172 / 38 | 229 / 66 | 269 / 47 | 269 / 35 | 53 / 17 |
| false errors / 1k lines | 2.06 | 2.68 | 4.42 | 5.87 | 0 |
| panics logged | 8 | 134 | 135 | 0 | 0 |

The `--quick` run of the same day (rover wins 14, rust-analyzer 26, ties 18) has the same winner on 41 of 58 metrics; the
differences are small-sample tail latencies and rates (ripgrep and serde only, 15 positions each) and time to ready, where
rover wins on ripgrep and serde but loses on tokio and clap. Its completion p50 was 417 vs 44 ms. The previous attempt's full run on the same commit (not kept)
differed by less than 10% on every latency median and memory number; clap's startup is the noisy exception (ready 12.1 vs
20.3 s, CPU until ready 19 vs 46 s).

## SB1.3 Where rover loses, by how much

Worst first (aggregate; the complete list with per-project values is at the end of `results/2026-12-11.md`):

1. **Edit-to-diagnostics: 31–100× slower.** A one-character edit in a string literal of a large file takes 3.1 s
   (p50) until the file's diagnostics are republished, vs 31 ms; after a seeded error 0.67 s vs 22 ms (p95 3.5 s vs
   0.13 s). The cost is per file and does not come from the harness: with only the edited file open it is still
   3.2 s on ripgrep's `defs.rs` (`open_scaling.py`, `results/2026-12-11-open-scaling.txt`), and it grows with the
   file size (169-line file: 89 ms vs 9 ms).
2. **Requests right after an edit queue behind diagnostics of every open document.** `update_diagnostics`
   (`rover-lsp/src/server.rs`) recomputes the diagnostics of *all* open documents on every change; a hover sent
   right after an edit takes 38 ms with 1 open file, 455 ms with 8 and 1.7 s with 15 (rust-analyzer: 22 ms
   regardless). This is why completion is 5.3× slower here (p50 200 vs 38 ms; p95 2.9×, max 2.1×) while Q3, with a
   single open file, measured 37 ms.
3. **Find references max 30.5×** (5.4 s vs 0.18 s on one tokio symbol; p95 1.7×).
4. **Semantic tokens 6–10×** (p50 43 vs 6.8 ms, p95 529 vs 64 ms, max 1.4 s vs 0.15 s; serde p95 1.3 s).
5. **Document symbols p95 2.1×, max 7.3×** (114 vs 16 ms, serde); workspace symbol p50 3.8× (9.8 vs 2.6 ms; rover's
   p95/max are 6–10× *better*).
6. **Panics: 277 vs 0.** 134 stale-PSI panics (`PsiNode(...) does not exist in the current file version`,
   `psi/element.rs:295`, in inference via `ImplLookup::select_without_confirm` → `RsTraitItem::is_auto`) on serde
   during the completion and seeded-error edits, i.e. Q1 problem 4 is back under this edit pattern; 143 MIR builder panics
   (`mir_place.rs:73/80`, Q3 problem 5) on tokio and ripgrep. No crash; the affected results are lost.
7. **False errors: 3.58 per 1k lines vs 0** (653 errors; 14.6% of files have one), the Q3 categories.
8. **Memory: peak RSS 2.2×** (4.3 vs 2.0 GiB geomean; serde/tokio/clap ≈ 6 GiB), **steady state 2.6×**.
9. **Diagnostics of the loaded project 2.4× later** (8.8 vs 3.6 s; clap 25 s vs 3.7 s), **CPU until ready 1.4×**
   (clap 46 vs 7 s), **ready 1.16×** (clap 20.3 vs 3.4 s; rover is faster on ripgrep, serde, rustlings-sol).
10. **Inlay hints p50 1.7×, p95 1.4×** (6.5 vs 3.9 ms, 46 vs 33 ms).
11. **6 cancelled completions** (`the request was cancelled by a change` with no client change in flight: background
    macro expansion, Q3 problem 12).

Rover wins on every quality metric except false errors (completion recall +6.8 pts, ranking slightly better, goto
+5 pts, references, workspace symbols +8 pts, seeded errors +16 pts thanks to unresolved names), on time to ready for
three of five projects, and on tail latency of hover, workspace symbols and inlay hints. Neither server reports the
seeded E0502 borrow error (`let r = &v; v.fill(1); r.len()` on a local array: rover's MIR borrow checker misses it).

## SB1.4 Repeating the scoreboard

```
rover/tools/bench/scoreboard.sh            # full: 5 projects, ~45 min on an idle host
rover/tools/bench/scoreboard.sh --quick    # ripgrep + serde, fewer samples, < 10 min
rover/tools/bench/scoreboard.sh serde      # selected projects; --replan to resample, --workdir DIR (default /tmp/qa)
python3 rover/tools/bench/report.py --runs /tmp/qa/bench-full --meta /tmp/qa/bench-full/meta.json \
    --json OUT.json --markdown OUT.md       # re-render from the raw runs
python3 rover/tools/bench/open_scaling.py --server rover --binary /tmp/qa/rover-lsp-bench \
    --plan /tmp/qa/bench-quick/ripgrep.plan.json --counts 1,8,15   # latency after an edit vs open documents
python3 rover/tools/qa/panics.py /tmp/qa/bench-full/logs           # panic signatures of the run
```

Raw per-server runs (all positions, hover texts, definitions, reference locations, seeded-error messages, false-error
examples, RSS timelines) stay in `/tmp/qa/bench-{full,quick}/`; server logs in `logs/`. Compare runs from the same
session or ratios to rust-analyzer, not absolute numbers from a loaded host.


# Scoreboard final (2026-12-12)

The Scoreboard v1 benchmark rerun at the end of the port, together with the full ported intellij-rust corpus. Nothing
was fixed during this run; it is a measurement. Results: `rover/tools/bench/results/2026-12-12.{json,md}` (complete
per-project tables with a winner per metric in the markdown) and `2026-12-12-corpus.txt` (corpus outcome table).

Setup: release `rover-lsp` of worktree HEAD `47a7488cfe` against rust-analyzer 1.100.1 (`20ddd01 2026-11-25`), rustc
1.100.1, same projects and commits as v1 (ripgrep `3e85c6c`, serde `0233d417`, tokio `b1ad4297`, clap `275db34e`,
rustlings-sol `e636ebe`), same method as SB1.1, default settings for both servers, 96 CPUs, load average 0.2 at the end of the
run. Command: `rover/tools/bench/scoreboard.sh --replan` (full, 5 projects, about 45 min); the corpus with
`rover/tools/corpus.sh REPORT` (4 min).

Two environment notes for reproducing it:

- The plans in `/tmp/qa/bench-full` left over from an earlier attempt that day were degraded (ripgrep's precision set
  had 1 file, clap's and rustlings-sol's 0, few or no seeded-error sites, no edit site for clap and
  rustlings-sol), so a first run with them is not comparable with v1 (it is not kept). `--replan` is needed after the
  `cargo check` output changes; the replanned precision set is again 583 files and 182,625 lines (v1: 182,186
  lines).
- ripgrep's `globset` and `ignore` benches use `#![feature]`, so `cargo check --workspace --all-targets` fails on
  stable and stops early; the plan then lacks most ripgrep files. I ran `RUSTC_BOOTSTRAP=1 cargo check --workspace
  --all-targets --keep-going` in `/tmp/qa/ripgrep` (target `/tmp/qa/target-ripgrep`) before planning. `scoreboard.sh` itself
  still prints the (ignored) cargo error for ripgrep. Cargo 1.100 stores dep-info under `target/debug/build/*/*/out/`;
  `compiled_files` finds it there.

## SBF.1 Headline

Wins over the 58 aggregate metrics: **rover 27, rust-analyzer 12, ties 19** (v1: rover 16, rust-analyzer 28, ties 14).
All 16 metrics that rover won in v1 it still wins; it gained 11: time to ready, time to diagnostics of the loaded project,
CPU until ready, peak RSS, completion p50/p95/max, find references p95/max, document symbols p95/max. Tied or
better than v1 on all quality metrics except the false-error rates, which fell from 653 to 7 errors. No crash, no request error
(v1: 6 cancelled completions). Rover still loses on edit-to-diagnostics (all six metrics), semantic tokens (three), hover p95,
RSS growth over edits and the panic count; they are the remaining gaps in SBF.4.

## SBF.2 Every metric: Scoreboard v1 vs final

Aggregate over the five projects as in SB1.2 (geometric mean over projects for startup and memory, pooled samples otherwise).
Winners use the tolerances of SB1.1 (tie within 5% or 50 ms for startup, 2 ms for latencies, 20 MiB, 1 point for rates).

| Metric | v1 rover | v1 rust-analyzer | v1 winner | final rover | final rust-analyzer | final winner |
|---|---:|---:|---|---:|---:|---|
| time to first diagnostics (s) | 0.06 | 0.03 | tie | 0.05 | 0.03 | tie |
| time to quiescent/ready (s) | 3.79 | 3.27 | RA | 1.11 | 3.32 | **rover** |
| time to diagnostics of the loaded project (s) | 8.82 | 3.63 | RA | 2.74 | 3.68 | **rover** |
| CPU time until ready (s) | 9.11 | 6.40 | RA | 2.21 | 6.57 | **rover** |
| peak RSS (MiB) | 4,346 | 1,983 | RA | 1,618 | 1,976 | **rover** |
| RSS after opening all sampled files (MiB) | 3,768 | 1,468 | RA | 1,443 | 1,472 | tie |
| RSS growth after 200 one-character edits (MiB) | 16 | 16 | tie | 44 | 17 | RA |
| completion p50 (ms) | 200 | 37.7 | RA | 30.1 | 37.7 | **rover** |
| completion p95 (ms) | 496 | 169 | RA | 106 | 167 | **rover** |
| completion max (ms) | 1,372 | 651 | RA | 378 | 649 | **rover** |
| hover p50 (ms) | 1.00 | 1.10 | tie | 1.40 | 1.10 | tie |
| hover p95 (ms) | 2.60 | 1.90 | tie | 4.80 | 1.80 | RA |
| hover max (ms) | 5.80 | 107 | **rover** | 24.3 | 108 | **rover** |
| go-to-definition p50 (ms) | 0.90 | 0.90 | tie | 1.10 | 1.00 | tie |
| go-to-definition p95 (ms) | 1.10 | 1.10 | tie | 1.40 | 1.20 | tie |
| go-to-definition max (ms) | 2.40 | 1.50 | tie | 3.20 | 1.40 | tie |
| find references p50 (ms) | 1.20 | 1.00 | tie | 1.40 | 1.00 | tie |
| find references p95 (ms) | 21.6 | 12.6 | RA | 5.10 | 12.7 | **rover** |
| find references max (ms) | 5,368 | 176 | RA | 58.3 | 175 | **rover** |
| document symbols p50 (ms) | 1.90 | 1.60 | tie | 1.40 | 1.60 | tie |
| document symbols p95 (ms) | 12.0 | 5.60 | RA | 3.40 | 6.10 | **rover** |
| document symbols max (ms) | 114 | 15.6 | RA | 14.0 | 16.7 | **rover** |
| workspace symbol search p50 (ms) | 9.80 | 2.60 | RA | 2.10 | 2.70 | tie |
| workspace symbol search p95 (ms) | 36.6 | 237 | **rover** | 7.30 | 228 | **rover** |
| workspace symbol search max (ms) | 48.0 | 508 | **rover** | 12.2 | 508 | **rover** |
| semantic tokens (full) p50 (ms) | 43.0 | 6.80 | RA | 17.3 | 7.10 | RA |
| semantic tokens (full) p95 (ms) | 529 | 63.8 | RA | 438 | 70.6 | RA |
| semantic tokens (full) max (ms) | 1,408 | 147 | RA | 1,115 | 158 | RA |
| inlay hints (whole file) p50 (ms) | 6.50 | 3.90 | RA | 5.90 | 4.40 | tie |
| inlay hints (whole file) p95 (ms) | 46.4 | 33.1 | RA | 34.0 | 32.9 | tie |
| inlay hints (whole file) max (ms) | 83.4 | 89.1 | **rover** | 60.8 | 89.0 | **rover** |
| signature help p50 (ms) | 0.80 | 0.90 | tie | 1.10 | 0.90 | tie |
| signature help p95 (ms) | 1.00 | 1.10 | tie | 1.20 | 1.10 | tie |
| signature help max (ms) | 1.10 | 1.30 | tie | 1.30 | 1.20 | tie |
| edit-to-diagnostics, 1-char edit in a large file p50 (ms) | 3,092 | 31.0 | RA | 599 | 30.3 | RA |
| edit-to-diagnostics, 1-char edit in a large file p95 (ms) | 3,607 | 107 | RA | 1,923 | 109 | RA |
| edit-to-diagnostics, 1-char edit in a large file max (ms) | 3,685 | 109 | RA | 1,939 | 113 | RA |
| edit-to-diagnostics, seeded error p50 (ms) | 667 | 21.8 | RA | 75.7 | 21.6 | RA |
| edit-to-diagnostics, seeded error p95 (ms) | 3,460 | 129 | RA | 1,010 | 116 | RA |
| edit-to-diagnostics, seeded error max (ms) | 5,596 | 246 | RA | 1,617 | 247 | RA |
| request errors and timeouts | 6 | 0 | RA | 0 | 0 | tie |
| completion recall: expected item offered (%) | 93.1% | 86.3% | **rover** | 94.0% | 86.3% | **rover** |
| completion ranking: expected item first (1 char typed) (%) | 58.1% | 56.5% | **rover** | 58.5% | 56.5% | **rover** |
| completion ranking: expected item in top 5 (1 char typed) (%) | 84.7% | 81.9% | **rover** | 85.1% | 81.9% | **rover** |
| completion ranking: mean reciprocal rank (1 char typed) | 0.70 | 0.67 | **rover** | 0.70 | 0.67 | **rover** |
| go-to-definition: a target returned (%) | 93.7% | 88.6% | **rover** | 93.7% | 88.6% | **rover** |
| go-to-definition accuracy vs unique-name grep truth (%) | 94.4% | 88.9% | **rover** | 94.4% | 88.9% | **rover** |
| hover shows a type (code block, no unknown) (%) | 93.3% | 89.8% | **rover** | 93.3% | 89.8% | **rover** |
| signature help present at method calls (%) | 92.9% | 92.9% | tie | 92.9% | 92.9% | tie |
| find references: recall vs grep count (unique names) (%) | 96.9% | 94.2% | **rover** | 96.9% | 94.2% | **rover** |
| find references: count equals grep count (%) | 94.7% | 90.7% | **rover** | 94.7% | 90.7% | **rover** |
| workspace symbol: definition found (type names) (%) | 98.0% | 90.0% | **rover** | 98.0% | 90.0% | **rover** |
| false errors per 1k lines on compiling code | 3.58 | 0.00 | RA | 0.04 | 0.00 | tie |
| files with a false error (%) | 14.6% | 0.0% | RA | 0.7% | 0.0% | tie |
| seeded errors reported at the right range (%) | 76.0% | 60.0% | **rover** | 78.0% | 60.0% | **rover** |
| seeded errors reported overlapping rustc's primary span (%) | 56.0% | 40.0% | **rover** | 58.0% | 40.0% | **rover** |
| server crashed | 0 | 0 | tie | 0 | 0 | tie |
| panics logged by the server | 277 | 0 | RA | 16 | 0 | RA |

Rover / rust-analyzer ratios of the final run that matter most (all lower is better for rover): ready 0.33×, loaded-project
diagnostics 0.74×, CPU until ready 0.34×, peak RSS 0.82×, completion p50/p95/max 0.80× / 0.64× / 0.58×, find references
p95/max 0.40× / 0.33×, workspace symbol p95/max 0.03× / 0.02×; hover p95 2.7×, semantic tokens p50/p95/max 2.4× / 6.2× / 7.1×,
edit-to-diagnostics p50/p95/max 19.8× / 17.6× / 17.1×, after a seeded error 3.5× / 8.7× / 6.6×.

Agreement (no winner): go-to-definition targets agree on 96.0% of the 225 positions both servers answer, reference counts
on 92.0% of 75 symbols (both unchanged). Seeded errors by kind (rover / rust-analyzer, of 10 each): type mismatch 10/10,
unresolved name 9/0, wrong argument count 10/10, missing field 10/10, borrow error (E0502) 0/0 (v1: unresolved name 8/0).

### Per project (rover / rust-analyzer)

| | ripgrep | serde | tokio | clap | rustlings-sol |
|---|---|---|---|---|---|
| ready (s) | **0.61** / 3.00 | **1.64** / 2.92 | **1.95** / 4.95 | **2.09** / 3.43 | **0.42** / 2.73 |
| diagnostics of the loaded project (s) | **2.15** / 3.72 | **2.52** / 2.94 | **5.00** / 6.03 | 4.21 / **3.71** | **1.34** / 2.76 |
| CPU until ready (s) | **1.35** / 5.83 | **2.64** / 5.78 | **4.08** / 10.6 | **3.84** / 7.70 | **0.94** / 4.47 |
| peak RSS (MiB) | **1,326** / 1,972 | **1,784** / 2,081 | **2,220** / 2,728 | 2,908 / **2,364** | **725** / 1,138 |
| RSS after opening all files (MiB) | **1,176** / 1,362 | 1,501 / 1,525 | **2,027** / 2,151 | 2,634 / **1,651** | **664** / 938 |
| completion p50 (ms) | **29.6** / 37.4 | **30.5** / 67.0 | **41.3** / 47.9 | 38.3 / 35.6 | **14.3** / 16.7 |
| edit-to-diagnostics p50 (ms) | 162 / **105** | 1,154 / **66.7** | 599 / **28.3** | 1,914 / **30.3** | 35.2 / **8.9** |
| edit-to-diagnostics after a seeded error p95 (ms) | 1,010 / **113** | 1,617 / **247** | 219 / **35.3** | 407 / **96.7** | 47.2 / **9.8** |
| semantic tokens p95 (ms) | 156 / **45.6** | 769 / **111** | 310 / **51.4** | 709 / **149** | 6.9 / **4.6** |
| false errors (errors in files) | 0 | 3 in 1 | 2 in 2 | 2 in 1 | 0 |
| panics logged | 1 | 0 | 15 | 0 | 0 |

(v1 edit-to-diagnostics p50: 3,092 / 3,511 / 1,390 / 3,265 / 89 ms; v1 peak RSS 3,111 / 5,969 / 6,302 / 6,165 / 2,150 MiB; v1
clap ready 20.3 s, CPU until ready 46.3 s.)

## SBF.3 Corpus

`rover/tools/corpus.sh` on the full ported intellij-rust test suite (`ROVER_CORPUS_REPORT` of 11,538 test methods), 229 s:

| Outcome | Tests |
|---|---:|
| pass | **11,256** |
| fail | 26 |
| panic | 0 |
| timeout | 0 |
| unsupported (no driver) | 0 |
| ignored | 256 (dropped by design: debugger 82, ML completion 15, build-sync UI 12, duplicates 11, IntelliLang 10, spellchecker, Grazie, coverage, RunAnything ..., plus 15 profiling loops) |
| total | 11,538 |

By test binary: syntax 122/122 pass; cargo 191 pass, 29 ignored; core 3,957 pass, 6 fail, 14 ignored; ide 6,679 pass,
20 fail, 213 ignored; toml 307/307 pass. 97.6% of all test methods pass and 99.8% of those that are not ignored by design (11,256 of
11,282).

The 26 failures, by cause:

| Tests | Count | What |
|---|---:|---|
| `RsCommenterTest` | 10 | the engine has no `LINE_COMMENT_ADD_SPACE` code style option (`CommentHolder::use_space_after_line_comment_token` always true) |
| `RsAutoIndentMacrosTest` | 7 | enter handling in a macro call or definition when a token follows on the same line (`text differs`: the continuation line gets a different indent than expected) |
| `RsCompletionTabOutTest` | 6 | `text differs` after completing a function, function with a variable, macro, generic struct and enum with block or tuple fields (the expected text has the caret after the inserted `)`/`>`/`}`) |
| `CargoTestRunnerTest` | 3 | test-tree for a tests source root (1) and doctest locations (2, "Could not find the test") |

All 26 are in `lang/core` (6), `ide` (17) and `rustSlowTests` (3) and none panics or times out.

## SBF.4 Remaining gaps, ranked

By how much rover loses on the final scoreboard and how visible it is in the editor (largest first):

1. **Edit-to-diagnostics, 1-character edit in a large file: 17–20× slower (599 ms p50, 1.9 s p95 vs 30 / 109 ms).**
   v1: 3.1 s (100×). Per edit site (file, lines): clap `command.rs` (5,293) 1.9 s, serde `private/de.rs` (3,499) 1.15 s,
   tokio `net/udp.rs` (2,359) 0.6 s, ripgrep `flags/defs.rs` (8,154) 0.16 s (v1 3.1 s), rustlings `iterators5.rs` (169) 35 ms;
   rust-analyzer 9–105 ms. The cost is not proportional to file size. Still the biggest gap and the one a user feels while typing.
2. **Edit-to-diagnostics after a seeded error: 3.5× p50, 8.7× p95, 6.6× max** (76 / 1,010 / 1,617 ms vs 22 / 116 / 247 ms;
   v1 667 / 3,460 / 5,596 ms). Same cause as 1 (a full diagnostics pass of the edited file after every change).
3. **Panics: 16 vs 0** (v1: 277). 15 on tokio and 1 on ripgrep, all in the MIR builder via the borrow checker inspection
   (`mir_place.rs:73` "deref projection of non-dereferenceable ty" ×15, `mir_place.rs:80` "index projection of non-indexable ty" ×1; Q3 problem 5).
   The 134 stale-PSI panics on serde of v1 are gone. No crash; the diagnostics of the affected function are lost.
4. **Semantic tokens: 2.4× p50, 6.2× p95, 7.1× max** (17 / 438 / 1,115 ms vs 7 / 71 / 158 ms; v1 43 / 529 / 1,408 ms).
   serde (p95 769 ms, max 1.1 s) and clap (709 ms) have the long tail, the median is slower on every project except rustlings-sol.
5. **Hover p95: 2.7×** (4.8 vs 1.8 ms; p50 1.4 vs 1.1 ms is a tie). Rover's hover, go-to-definition and signature help
   medians are 0.2–0.4 ms slower than in v1 (hover p50 1.0 → 1.4 ms, p95 2.6 → 4.8 ms; go-to-definition p50 0.9 → 1.1; signature
   help 0.8 → 1.1), still ties except hover p95. Hover max is 24 ms on one serde position (rust-analyzer 1.6 ms), though rover's max is 4.5× better overall.
6. **RSS growth over 200 edits: +44 vs +17 MiB** (v1 tie at 16). clap +165 MiB (rust-analyzer +6) and tokio +25 (+1); ripgrep +18
   (rust-analyzer +59). Not a leak that was shown to be linear, but worth a longer edit run.
7. **clap is the remaining heavy project:** peak RSS 2,908 vs 2,364 MiB, steady state 2,634 vs 1,651 MiB (1.6×), diagnostics of
   the loaded project 4.2 vs 3.7 s, completion p50 38 vs 36 ms, find references 58 ms vs 1 ms on one symbol. All other projects
   are smaller than rust-analyzer in memory and startup.
8. **Remaining false errors: 7 (0.04 per 1k lines, 0.7% of files; v1 653 / 3.58 / 14.6%)**, counted as a tie by the 1-point
   rule but not zero: serde `test_suite/tests/test_annotations.rs` 3× `Unresolved reference: TestTagged`, tokio `macros_test.rs`
   `Unresolved reference: test` and `rt_blocking_thread_exhaust.rs` `rlimit`, clap `clap_bench/benches/ripgrep.rs` 2× `Use of moved value`.
9. **Smaller quality gaps**: signature help present at method calls on ripgrep, serde and tokio (94 / 94 / 76% vs 100 / 100 / 82%, aggregate tie at 92.9%);
   hover shows a type on serde 88.2% vs 92.2%; completion recall on serde 90% vs 92%, top-5 on serde and rustlings-sol; find references exact count on ripgrep 86.7% vs 93.3%.
   Neither server reports the seeded E0502 borrow error (0/10 both).
10. **Ties by tolerance that are still slower in absolute terms:** inlay hints p50 1.3×, go-to-definition max 3.2 vs 1.4 ms, time to
    first diagnostics 0.05 vs 0.03 s, find references p50 1.4 vs 1.0 ms.
11. **Corpus: 26 failing tests** in four classes (SBF.3): `LINE_COMMENT_ADD_SPACE` option (10), macro auto-indent (7), completion tab-out (6), cargo test runner (3).

Compared with SB1.3, gaps 2 (requests queue behind diagnostics of all open documents; completion p50 is now 0.8× rust-analyzer's), 3 (find references max),
5 (document symbols), 8 (memory) and 9 (startup) of v1 are closed; gaps 1 (edit latency), 4 (semantic tokens) and 6 (panics) are smaller but open, and 7
(false errors) is down by 99%.

## SBF.5 Repeating the final run

```
rover/tools/bench/scoreboard.sh --replan            # full, ~45 min; see the environment notes above for ripgrep
rover/tools/corpus.sh /tmp/corpus.jsonl             # full corpus, ~4 min; summary in 2026-12-12-corpus.txt
```


# Scoreboard round 2 (2026-12-12)

The Scoreboard v1 benchmark and the full ported intellij-rust corpus rerun after round 2 of the port (edit-to-diagnostics,
semantic tokens, panics / hover / edit-memory work). Nothing was fixed during this run; it is a measurement. Results:
`rover/tools/bench/results/2026-12-12-round2.{json,md}` (complete per-project tables with a winner per metric in the
markdown) and `2026-12-12-round2-corpus.txt` (corpus outcome table). `scoreboard.sh` names its output after the date, which is
the same as the one of "Scoreboard final", so the new files were renamed to `-round2` and the final ones restored.

Setup: release `rover-lsp` of worktree HEAD `327cc8933b` against rust-analyzer 1.100.1 (`20ddd01 2026-11-25`), rustc 1.100.1,
same projects and commits as before (ripgrep `3e85c6c`, serde `0233d417`, tokio `b1ad4297`, clap `275db34e`, rustlings-sol `e636ebe`),
same method as SB1.1, default settings for both servers, 96 CPUs. Other agents were using the host while the worktree was
being prepared (load average 21 before the run); during the benchmark it was idle (load average 0.3 at the end), and the
corpus run started at load 0.0. Command: `rover/tools/bench/scoreboard.sh --replan` (31 min for 5 projects, shorter than the
45 min of the earlier runs because the edit and seeded-error steps no longer wait seconds for diagnostics);
the corpus with `bash rover/tools/corpus.sh REPORT` (232 s; the script is not executable in this checkout).
The replanned precision set is the same 583 files as in the final run (ripgrep 101 files, serde 87, tokio 150 of 705, clap 150 of 258,
rustlings-sol 95), the edit sites are the same files as in the final run.

Reproduction note beyond SBF's environment notes: the ripgrep `RUSTC_BOOTSTRAP=1 cargo check --workspace --all-targets --keep-going`
in `/tmp/qa/ripgrep` failed with `E0463: can't find crate for grep` on the stale `/tmp/qa/target-ripgrep`; `cargo clean -p grep -p ripgrep`
(same target dir) followed by the same command fixed it, and the replan then found all compiled ripgrep files.

## SBR2.1 Headline

Wins over the 58 aggregate metrics: **rover 32, rust-analyzer 6, ties 20** (final: rover 27, rust-analyzer 12, ties 19; v1: 16 / 28 / 14).
Rover wins everything it won in the final run and gained five more (edit-to-diagnostics p95 and max; seeded-error edit-to-diagnostics
p50, p95 and max); RSS growth over edits (+10 vs +18 MiB) and panics (0 vs 0) went from rust-analyzer wins to ties.
One metric moved the other way, by noise: inlay hints p95 (35.5 vs 32.9 ms, was a tie at 34.0 vs 32.9 ms).
No crash, no request error, **no panic** (final: 16), 7 false errors in 583 files (unchanged), all quality metrics identical to the final run.
Rust-analyzer still wins six metrics: semantic tokens p50 / p95 / max, hover p95, inlay hints p95 and edit-to-diagnostics p50 of a
1-character edit. The corpus passes 11,258 of 11,538 tests (final 11,256); 24 fail (final 26).

## SBR2.2 Every metric: final vs round 2

Aggregate over the five projects as in SB1.2 (geometric mean over projects for startup and memory, arithmetic mean for RSS growth,
pooled samples otherwise); tolerances of SB1.1. Rust-analyzer's own numbers moved by less than 10% between the two runs (sign
of the noise on this host), except signature help p50 (0.9 → 1.0 ms).

| Metric | final rover | final rust-analyzer | final winner | round 2 rover | round 2 rust-analyzer | round 2 winner |
|---|---:|---:|---|---:|---:|---|
| time to first diagnostics (s) | 0.05 | 0.03 | tie | 0.05 | 0.03 | tie |
| time to quiescent/ready (s) | 1.11 | 3.32 | **rover** | 1.11 | 3.32 | **rover** |
| time to diagnostics of the loaded project (s) | 2.74 | 3.68 | **rover** | 2.74 | 3.68 | **rover** |
| CPU time until ready (s) | 2.21 | 6.57 | **rover** | 2.20 | 6.55 | **rover** |
| peak RSS (MiB) | 1,618 | 1,976 | **rover** | 1,585 | 1,989 | **rover** |
| RSS after opening all sampled files (MiB) | 1,443 | 1,472 | tie | 1,439 | 1,475 | tie |
| RSS growth after 200 one-character edits (MiB) | 44 | 17 | RA | 10 | 18 | tie |
| completion p50 (ms) | 30.1 | 37.7 | **rover** | 28.4 | 37.5 | **rover** |
| completion p95 (ms) | 106 | 167 | **rover** | 103 | 166 | **rover** |
| completion max (ms) | 378 | 649 | **rover** | 380 | 655 | **rover** |
| hover p50 (ms) | 1.40 | 1.10 | tie | 1.40 | 1.10 | tie |
| hover p95 (ms) | 4.80 | 1.80 | RA | 4.70 | 1.90 | RA |
| hover max (ms) | 24.3 | 108 | **rover** | 23.5 | 110 | **rover** |
| go-to-definition p50 (ms) | 1.10 | 1.00 | tie | 1.10 | 1.00 | tie |
| go-to-definition p95 (ms) | 1.40 | 1.20 | tie | 1.40 | 1.20 | tie |
| go-to-definition max (ms) | 3.20 | 1.40 | tie | 3.00 | 1.40 | tie |
| find references p50 (ms) | 1.40 | 1.00 | tie | 1.30 | 1.00 | tie |
| find references p95 (ms) | 5.10 | 12.7 | **rover** | 4.70 | 12.4 | **rover** |
| find references max (ms) | 58.3 | 175 | **rover** | 50.4 | 173 | **rover** |
| document symbols p50 (ms) | 1.40 | 1.60 | tie | 1.30 | 1.60 | tie |
| document symbols p95 (ms) | 3.40 | 6.10 | **rover** | 3.50 | 5.90 | **rover** |
| document symbols max (ms) | 14.0 | 16.7 | **rover** | 13.1 | 15.8 | **rover** |
| workspace symbol search p50 (ms) | 2.10 | 2.70 | tie | 1.90 | 2.50 | tie |
| workspace symbol search p95 (ms) | 7.30 | 228 | **rover** | 7.70 | 226 | **rover** |
| workspace symbol search max (ms) | 12.2 | 508 | **rover** | 11.5 | 519 | **rover** |
| semantic tokens (full) p50 (ms) | 17.3 | 7.10 | RA | 12.2 | 7.40 | RA |
| semantic tokens (full) p95 (ms) | 438 | 70.6 | RA | 212 | 72.1 | RA |
| semantic tokens (full) max (ms) | 1,115 | 158 | RA | 495 | 153 | RA |
| inlay hints (whole file) p50 (ms) | 5.90 | 4.40 | tie | 5.80 | 4.30 | tie |
| inlay hints (whole file) p95 (ms) | 34.0 | 32.9 | tie | 35.5 | 32.9 | RA |
| inlay hints (whole file) max (ms) | 60.8 | 89.0 | **rover** | 60.3 | 90.1 | **rover** |
| signature help p50 (ms) | 1.10 | 0.90 | tie | 1.10 | 1.00 | tie |
| signature help p95 (ms) | 1.20 | 1.10 | tie | 1.20 | 1.20 | tie |
| signature help max (ms) | 1.30 | 1.20 | tie | 1.30 | 1.20 | tie |
| edit-to-diagnostics, 1-char edit in a large file p50 (ms) | 599 | 30.3 | RA | 37.5 | 29.7 | RA |
| edit-to-diagnostics, 1-char edit in a large file p95 (ms) | 1,923 | 109 | RA | 62.2 | 109 | **rover** |
| edit-to-diagnostics, 1-char edit in a large file max (ms) | 1,939 | 113 | RA | 62.6 | 112 | **rover** |
| edit-to-diagnostics, seeded error p50 (ms) | 75.7 | 21.6 | RA | 20.7 | 23.0 | **rover** |
| edit-to-diagnostics, seeded error p95 (ms) | 1,010 | 116 | RA | 41.1 | 118 | **rover** |
| edit-to-diagnostics, seeded error max (ms) | 1,617 | 247 | RA | 68.6 | 248 | **rover** |
| request errors and timeouts | 0 | 0 | tie | 0 | 0 | tie |
| completion recall: expected item offered | 94.0% | 86.3% | **rover** | 94.0% | 86.3% | **rover** |
| completion ranking: expected item first (1 char typed) | 58.5% | 56.5% | **rover** | 58.5% | 56.5% | **rover** |
| completion ranking: expected item in top 5 (1 char typed) | 85.1% | 81.9% | **rover** | 85.1% | 81.9% | **rover** |
| completion ranking: mean reciprocal rank (1 char typed) | 0.70 | 0.67 | **rover** | 0.70 | 0.67 | **rover** |
| go-to-definition: a target returned | 93.7% | 88.6% | **rover** | 93.7% | 88.6% | **rover** |
| go-to-definition accuracy vs unique-name grep truth | 94.4% | 88.9% | **rover** | 94.4% | 88.9% | **rover** |
| hover shows a type (code block, no unknown) | 93.3% | 89.8% | **rover** | 93.3% | 89.8% | **rover** |
| signature help present at method calls | 92.9% | 92.9% | tie | 92.9% | 92.9% | tie |
| find references: recall vs grep count (unique names) | 96.9% | 94.2% | **rover** | 96.9% | 94.2% | **rover** |
| find references: count equals grep count | 94.7% | 90.7% | **rover** | 94.7% | 90.7% | **rover** |
| workspace symbol: definition found (type names) | 98.0% | 90.0% | **rover** | 98.0% | 90.0% | **rover** |
| false errors per 1k lines on compiling code | 0.04 | 0.00 | tie | 0.04 | 0.00 | tie |
| files with a false error | 0.7% | 0.0% | tie | 0.7% | 0.0% | tie |
| seeded errors reported at the right range | 78.0% | 60.0% | **rover** | 78.0% | 60.0% | **rover** |
| seeded errors reported overlapping rustc's primary span | 58.0% | 40.0% | **rover** | 58.0% | 40.0% | **rover** |
| server crashed | 0 | 0 | tie | 0 | 0 | tie |
| panics logged by the server | 16 | 0 | RA | 0 | 0 | tie |

Rover / rust-analyzer ratios of this run (lower is better for rover): ready 0.33×, loaded-project diagnostics 0.74×, CPU until ready
0.34×, peak RSS 0.80×, completion p50/p95/max 0.76× / 0.62× / 0.58×, find references p95/max 0.38× / 0.29×, document symbols p95/max
0.59× / 0.83×, workspace symbol p95/max 0.03× / 0.02×, hover max 0.21×, inlay hints max 0.67×, edit-to-diagnostics p50/p95/max
1.26× / 0.57× / 0.56× (final 19.8× / 17.6× / 17.1×), after a seeded error 0.90× / 0.35× / 0.28× (final 3.5× / 8.7× / 6.6×);
hover p95 2.5×, semantic tokens p50/p95/max 1.65× / 2.9× / 3.2× (final 2.4× / 6.2× / 7.1×), inlay hints p95 1.08×.

Agreement (no winner): go-to-definition targets agree on 96.0% of the 225 positions both servers answer, reference counts on 92.0% of
75 symbols (both unchanged). Seeded errors by kind (rover / rust-analyzer, of 10 each): type mismatch 10/10, unresolved name 9/0,
wrong argument count 10/10, missing field 10/10, borrow error (E0502) 0/0 (as in the final run).

### Per project (rover / rust-analyzer; final run's rover value in brackets where it changed a lot)

| | ripgrep | serde | tokio | clap | rustlings-sol |
|---|---|---|---|---|---|
| ready (s) | **0.61** / 3.00 | **1.62** / 2.89 | **1.97** / 4.92 | **2.11** / 3.43 | **0.42** / 2.74 |
| diagnostics of the loaded project (s) | **2.14** / 3.73 | **2.51** / 2.95 | **5.07** / 6.02 | 4.28 / **3.70** | **1.34** / 2.77 |
| CPU until ready (s) | **1.34** / 5.81 | **2.61** / 5.82 | **4.09** / 10.6 | **3.90** / 7.46 | **0.93** / 4.51 |
| peak RSS (MiB) | **1,295** / 1,995 | **1,791** / 2,155 | **2,141** / 2,722 | 2,824 / **2,318** | **714** / 1,148 |
| RSS after opening all files (MiB) | **1,167** / 1,365 | 1,534 / 1,529 | **2,014** / 2,149 | 2,633 / **1,647** | **650** / 945 |
| RSS growth after 200 edits (MiB) | 12 [18] / 74 | 6 [16] / 11 | -4 [25] / 1 | 35 [165] / **5** | 1 / 0 |
| completion p50 (ms) | **27.6** / 37.2 | **29.0** / 65.6 | **40.4** / 48.1 | 37.6 / 35.7 | **14.2** / 16.9 |
| edit-to-diagnostics p50 (ms), edit-site file lines | **61.6** [162] / 106 (8,154) | 43.3 [1,154] / 64.9 (3,499) | 37.5 [599] / **28.3** (2,359) | **19.1** [1,914] / 29.7 (5,293) | 13.8 [35.2] / **9.1** (169) |
| edit-to-diagnostics after a seeded error p95 (ms) | **47.4** [1,010] / 114 | **38.1** [1,617] / 248 | 68.6 [219] / **34.4** | **41.1** [407] / 93.7 | 26.0 [47.2] / **9.8** |
| semantic tokens p50 / p95 (ms) | 19.9 / 89.6 vs **12.2 / 46.0** | 24.2 / 340 vs **16.1 / 111** | 10.2 / 141 vs **7.5 / 51.6** | 18.1 / 484 vs **10.3 / 150** | 2.2 / 5.6 vs 2.4 / 5.0 |
| hover p95 (ms) | 3.9 / 1.9 | 5.2 / **1.5** | 5.3 / **2.2** | 5.1 / **2.2** | 4.7 / **2.0** |
| false errors (errors in files) | 0 | 3 in 1 | 2 in 2 | 2 in 1 | 0 |
| panics logged | 0 [1] | 0 | 0 [15] | 0 | 0 |

(Semantic tokens in the final run, rover p50 / p95: ripgrep 28 / 156, serde 38 / 769, tokio 15 / 310, clap 26 / 709, rustlings-sol 2.5 / 6.9 ms.)

## SBR2.3 Corpus

`bash rover/tools/corpus.sh` on the full ported intellij-rust test suite (11,538 test methods), 232 s:

| Outcome | Tests |
|---|---:|
| pass | **11,258** |
| fail | 24 |
| panic | 0 |
| timeout | 0 |
| unsupported (no driver) | 0 |
| ignored | 256 (dropped by design, unchanged) |
| total | 11,538 |

By test binary: syntax 122/122 pass; cargo 191 pass, 29 ignored; core 3,957 pass, 6 fail, 14 ignored; ide 6,681 pass, 18 fail,
213 ignored; toml 307/307 pass. 97.6% of all test methods pass and 99.8% of those not ignored by design (11,258 of 11,282).
Final run: 11,256 pass, 26 fail; the difference is `CargoTestRunnerTest` (3 → 1 failing; only `test doctests statuses` still fails).
The 24 failures, by cause:

| Tests | Count | What |
|---|---:|---|
| `RsCommenterTest` | 10 | the engine has no `LINE_COMMENT_ADD_SPACE` code style option |
| `RsAutoIndentMacrosTest` | 7 | enter handling in a macro call or definition when a token follows on the same line (`text differs`) |
| `RsCompletionTabOutTest` | 6 | `text differs` after completing a function, macro, generic struct and enum with block or tuple fields (caret position) |
| `CargoTestRunnerTest` | 1 | `test doctests statuses`: the doctest test-tree differs from the expected statuses and ordering |

None panics or times out. Failures by area: lang/core 6, ide 17, rustSlowTests 1.

## SBR2.4 Winners and remaining gaps

**Rover wins (32 aggregate metrics):** startup (ready 0.33×, loaded-project diagnostics 0.74×, CPU until ready 0.34×), peak RSS (0.80×), completion
latency (p50 / p95 / max), hover max, find references p95 / max, document symbols p95 / max, workspace symbol p95 / max, inlay hints max,
edit-to-diagnostics p95 / max and after a seeded error (p50 / p95 / max), and every quality metric except the ties (completion recall, top-1, top-5, MRR,
go-to-definition present and accuracy, hover shows a type, references recall and exact count, workspace symbol hit rate, seeded errors at the right range and at
rustc's span).
**Rust-analyzer wins (6):** semantic tokens p50 / p95 / max, hover p95, inlay hints p95, edit-to-diagnostics p50.
**Ties (20):** the sub-tolerance latencies (hover p50, go-to-definition, find references p50, document and workspace symbol p50, inlay hints p50, signature help),
steady-state RSS, RSS growth, request errors, signature help present, false errors (0.04 per 1k lines, 0.7% of files), crashes and panics.

Remaining gaps, largest first:

1. **Semantic tokens: 1.65× p50, 2.9× p95, 3.2× max** (12.2 / 212 / 495 ms vs 7.4 / 72 / 153 ms; final 17 / 438 / 1,115 ms). Slower on every project except
   rustlings-sol; clap (p95 484 ms) and serde (340 ms) have the long tail, ripgrep 90 ms, tokio 141 ms.
2. **Hover p95: 2.5×** (4.7 vs 1.9 ms; final 4.8 vs 1.8). Slower than rust-analyzer's 1.5–2.2 ms on every project; the p50 (1.4 vs 1.1 ms) is a tie. Hover max
   23.5 ms on one serde position (rust-analyzer 1.7 ms) while rover's max is 4.7× better overall.
3. **Edit-to-diagnostics p50 of a 1-character edit: 1.26×** (37.5 vs 29.7 ms; final 19.8×). Rover is faster on ripgrep, serde and clap, slower on tokio (37.5 vs 28.3 ms)
   and rustlings-sol (13.8 vs 9.1 ms). After a seeded error rover loses on tokio (p95 68.6 vs 34.4 ms), rustlings-sol (26.0 vs 9.8 ms) and clap p50 (24.0 vs 18.4 ms),
   though the aggregate is a rover win.
4. **Inlay hints p95: 1.08×** (35.5 vs 32.9 ms; rustlings-sol 6.9 vs 2.3 ms) and p50 1.35× (5.8 vs 4.3 ms, a tie by tolerance).
5. **clap is the remaining heavy project:** peak RSS 2,824 vs 2,318 MiB, steady state 2,633 vs 1,647 MiB (1.6×), diagnostics of the loaded project 4.28 vs 3.70 s,
   RSS growth over 200 edits +35 vs +5 MiB (final +165), find references 50 ms vs 1.1 ms on one symbol. All other projects use less memory and start faster than rust-analyzer.
6. **Remaining false errors: 7 (0.04 per 1k lines, 0.7% of files), unchanged:** serde `test_suite/tests/test_annotations.rs` 3× `Unresolved reference: TestTagged`,
   tokio `macros_test.rs` `Unresolved reference: test` and `rt_blocking_thread_exhaust.rs` `Unresolved reference: rlimit`, clap `clap_bench/benches/ripgrep.rs`
   2× `Use of moved value`.
7. **Smaller quality gaps (unchanged):** signature help present at method calls on ripgrep, serde and tokio (94 / 94 / 76% vs 100 / 100 / 82%; aggregate tie at 92.9%);
   hover shows a type on serde 88.2% vs 92.2%; completion recall on serde 90% vs 92%; top-5 on serde and rustlings-sol; find references exact count on ripgrep
   86.7% vs 93.3%; completion p95/max on tokio and rustlings-sol (109 vs 95 ms; 68 vs 51 ms). Neither server reports the seeded E0502 borrow error (0/10 both).
8. **Ties by tolerance that are still slower in absolute terms:** hover p50 1.4 vs 1.1 ms, go-to-definition max 3.0 vs 1.4 ms, time to first diagnostics 0.05 vs 0.03 s,
   find references p50 1.3 vs 1.0 ms, signature help p50 1.1 vs 1.0 ms.
9. **Corpus: 24 failing tests** in four classes (SBR2.3): `LINE_COMMENT_ADD_SPACE` option (10), macro auto-indent (7), completion tab-out (6), cargo test runner doctests (1).

Closed since the final run: edit-to-diagnostics after a seeded error (3.5× / 8.7× / 6.6× slower → 0.90× / 0.35× / 0.28×), edit-to-diagnostics p95 / max (17× → 0.6×), panics (16 → 0),
RSS growth over edits (+44 → +10 MiB; clap +165 → +35).

## SBR2.5 Repeating the round 2 run

```
bash rover/tools/bench/scoreboard.sh --replan   # full, ~31 min; for ripgrep see the environment notes of "Scoreboard final" and the note above
bash rover/tools/corpus.sh /tmp/corpus.jsonl    # full corpus, ~4 min; summary in 2026-12-12-round2-corpus.txt
```

`scoreboard.sh` writes `results/<date>.{json,md}`; rename or move the files of an earlier run of the same day first.

# QA round 4: eleven projects (2026-12-13)

Real-world QA of `rover-lsp` beyond the five scoreboard projects: six new workspaces with different Rust (async extractor
traits, heavy generics and proc macros, regex engines, data parallelism, a 2,000-file workspace, an editor), the
scoreboard measurements on all eleven, and a new edit-loop stress test. Nothing was fixed; every problem is clustered by
root cause with a minimal reproduction in `rover/tools/qa/repro/q4` (and `repro/q4_diesel`), and the fix tasks are in
`rover/plan/qa_tasks.json` (`Q4F01`–`Q4F12`).

Setup: release `rover-lsp` of worktree HEAD `643b3d38e9` (the Scoreboard round 2 commit) against rust-analyzer 1.100.1
(`20ddd01 2026-11-25`), rustc/cargo 1.100.1, both with default settings (rust-analyzer `checkOnSave: false`). Raw runs
in `/tmp/s5-q4/bench-full/`; kept in the repository: `rover/tools/bench/results/2026-12-13-q4.{json,md}` (the full
scoreboard, per-project tables with a winner per metric) and `rover/tools/qa/results/q4/` (`problems.{rover,ra}.json`:
every false error, slow request and request error; `stress.json`: the edit-loop results; `panics.stress.txt`).

Caveats:

- **Three projects ran concurrently** (one server per project at a time, rover then rust-analyzer per project, never both
  servers of a project at once) because diesel's rover run alone took 78 min. The host has 96 CPUs and the load average was 3–20.
  Compare ratios to rust-analyzer per project, not absolute times with earlier rounds.
- **diesel cannot pass `cargo check --workspace --all-targets` with any feature set**: its test targets need exactly one
  database backend, and unifying the members' features enables all of them (E0428/E0425 in `diesel` lib tests,
  `diesel_derives`, `diesel_cli` tests). The check used is `cargo check --workspace --lib --bins --examples` plus
  `cargo check -p diesel --all-targets --features sqlite`, both clean. Because the first (failed) all-target check
  left dep-info behind, the diesel precision set contains 39 integration-test files that only compile with exactly one
  backend feature. Their 973 errors (19 files: `diesel_tests` 945 and `diesel_dynamic_schema` 18 unresolved schema items,
  since rover enables only default features, i.e. no backend; `diesel_cli` 10 duplicate definitions, since its *default*
  features enable all three backends) are configuration, not false positives, and are excluded below. The scoreboard
  tables include them.
- ripgrep (2), regex and rayon (1 each) have nightly-only targets (`#![feature(test)]` benches, `rayon-demo` tests); the
  checks use `--keep-going` and everything else compiles. The `E0554` rover reports in `rayon-demo/src/main.rs`
  (`#![cfg_attr(test, feature(test))]`) is correct for that test target.
- rust-analyzer reports 56 errors on helix (`expected Result<(), Error>, found ()` and similar in ordinary code); they
  are rust-analyzer's problem and not investigated.
- The existing scoreboard plans were recomputed (`--replan`) for all eleven projects with the same seeds; sample sizes are
  those of SB1.1 (51 positions, 15 reference targets, 10 symbol queries, 10 seeded errors, ≤150 precision files).

## Q4.1 Projects

| Project | Commit | Precision files (of those `cargo check` compiled) | Entry | Notes |
|---|---|---|---|---|
| `BurntSushi/ripgrep` | `3e85c6c` | 101 | `crates/core/main.rs` | as before |
| `serde-rs/serde` | `0233d41` | 87 | `serde/src/lib.rs` | as before |
| `tokio-rs/tokio` | `b1ad429` | 150 of 705 | `tokio/src/lib.rs` | as before |
| `clap-rs/clap` | `275db34` | 150 of 249 | `src/lib.rs` | as before |
| `rustlings-sol` | `e636ebe` | 95 | `solutions/00_intro/intro1.rs` | as before |
| **`tokio-rs/axum`** | `ad697e7a04` | 103 | `axum/src/lib.rs` | async, extractor traits, `#[debug_handler]`, `tower` services |
| **`diesel-rs/diesel`** | `951e705cfb` | 150 of 660 | `diesel/src/lib.rs` | heavy generics (query DSL), proc macros (`table!`, derives, `#[declare_sql_function]`), doc tests with `include!` |
| **`rust-lang/regex`** | `fde4946d4a` | 150 of 213 | `src/lib.rs` | regex-syntax, regex-automata, regex-lite |
| **`rayon-rs/rayon`** | `599425d4a4` | 150 of 187 | `src/lib.rs` | parallel iterator adapters, deep trait hierarchies |
| **`nushell/nushell`** | `61c81b13d2` | 150 of 2,017 | `src/main.rs` | 2,000-file workspace, custom test harness, polars plugin |
| **`helix-editor/helix`** | `ffcec2edeb` | 150 of 230 | `helix-term/src/main.rs` | bitflags 2, ropey, tree-sitter |

All are clones under a slot directory (`scoreboard.sh --workdir`); `scoreboard.sh` knows the new projects (repository,
commit, entry, diesel's check command) and runs all eleven with `--all`.

## Q4.2 Headline

Aggregate over the eleven projects (`results/2026-12-13-q4.md`): **rover 28 wins, rust-analyzer 15, ties 15** (round 2 on
five projects: 32 / 6 / 20). Without diesel (10 projects): rover 31 / 10 / 17.

| | rover | rust-analyzer |
|---|---:|---:|
| ready (geomean) | **2.65 s** | 4.74 s |
| diagnostics of the loaded project (geomean) | 8.65 s | **5.38 s** (rover slower on all 11) |
| peak RSS (geomean) | **2,366 MiB** | 2,985 MiB (nushell 6.3 vs 12.4 GiB) |
| completion recall / top-1 with one char (10 projects without diesel) | **94.1%** / 54.1% | 84.3% / **55.1%** |
| completion recall / top-1, diesel | 24.0% / 14.0% | **68.0% / 44.0%** (rover's requests time out) |
| go-to-definition present / hover shows a type | **93.2% / 92.9%** | 87.7% / 88.9% |
| false errors on compiling code (excl. diesel configuration, Q4 caveats) | **1,387** in 74 of 1,397 files (diesel 1,209) | 57 (56 helix, rust-analyzer's own) |
| – without diesel | **178** in 51 files (nushell 94, helix 46, axum 13, rayon 11, regex 7) | |
| request errors and timeouts (scoreboard) | **85** (diesel 77, axum 8; 38 of them `cancelled by a change`) | 0 |
| requests or first-open diagnostics > 1 s | 117 (diesel 45, nushell 30) | 44 |
| panics (scoreboard / stress) | 0 / **549** (serde 537, helix 6, rayon 6) | 0 / 0 |
| stale diagnostics after undo (stress) | 5 (diesel, warnings only, Q4.5) | 0 |
| crashes | 0 | 0 |

Readout: rover is still ahead on every navigation and recall metric and on startup and memory, and is clean on the five
known projects (7 false errors, as in round 2). The new projects expose four serious problems: **diesel is unusable**
(diagnostics of some files never arrive, completion/hover time out, 1,171 false errors in doc tests), **stale-PSI panics
are back under syntax-breaking edits** (549 in the stress test), **nushell is 2–3× slower than rust-analyzer after an edit**,
and several mid-size false-positive families (built-in attributes by path / custom `#[test]`, bitflags 2, associated-type
bounds, method/operator probing).

Per project (rover / rust-analyzer):

| | ripgrep | serde | tokio | clap | sol | axum | diesel | regex | rayon | nushell | helix |
|---|---|---|---|---|---|---|---|---|---|---|---|
| false errors (files) | 0 / 0 | 3 (1) / 0 | 2 (2) / 0 | 2 (1) / 0 | 0 / 0 | 13 (9) / 0 | 1,209 (23) / 0 | 7 (5) / 0 | 11 (5) / 0 | 94 (16) / 1 | 46 (12) / 56 (31) |
| ready (s) | 1.7 / 3.0 | 2.1 / 2.9 | 3.0 / 5.0 | 4.0 / 3.5 | 0.7 / 2.8 | 3.0 / 5.9 | 5.6 / 10.4 | 1.0 / 3.1 | 2.6 / 4.8 | 10.1 / 11.0 | 3.5 / 6.1 |
| diagnostics of the loaded project (s) | 5.8 / 3.8 | 5.5 / 3.0 | 8.8 / 6.1 | 8.9 / 3.8 | 4.0 / 2.8 | 8.9 / 6.0 | 18.4 / 10.4 | 5.0 / 3.2 | 8.3 / 4.8 | 29.8 / 22.9 | 9.9 / 6.8 |
| peak RSS (MiB) | 1,459 / 1,983 | 1,827 / 2,162 | 2,386 / 2,679 | 3,073 / 2,316 | 794 / 1,110 | 2,516 / 3,314 | 4,838 / 8,205 | 1,620 / 2,051 | 2,226 / 2,504 | 6,338 / 12,449 | 3,012 / 3,265 |
| completion recall | 98 / 86 | 90 / 92 | 90 / 77 | 92 / 78 | 100 / 98 | 87 / 64 | **24 / 68** | 100 / 88 | 96 / 94 | 100 / 84 | 88 / 82 |
| completion p50 (ms) | 30 / 42 | 31 / 70 | 46 / 68 | 41 / 43 | 16 / 17 | 70 / 139 | 70 / 144 | 30 / 46 | 24 / 40 | **362 / 212** | 88 / 85 |
| edit-to-diagnostics p50, 1-char edit (ms) | 65 / 108 | 44 / 69 | 39 / 48 | 24 / 36 | 14 / 9 | 73 / 68 | – | 25 / 688 | 42 / 30 | **407 / 161** | 124 / 137 |
| edit-to-diagnostics p50 after a seeded error (ms) | 29 / 42 | 24 / 59 | 24 / 42 | 27 / 22 | 14 / 8 | 42 / 89 | **464 / 136** | 22 / 53 | 22 / 21 | **272 / 95** | 28 / 53 |
| semantic tokens p95 (ms) | 92 / 46 | 363 / 111 | 136 / 54 | 476 / 138 | 5 / 4 | 266 / 102 | 2,636 / 1,972 (max) | 220 / 96 | 111 / 94 | 244 / 210 | 170 / 97 |
| request errors + timeouts | 0 | 0 | 0 | 0 | 0 | 8 / 0 | **77** / 0 | 0 | 0 | 0 | 0 |
| requests > 1 s, incl. first-open diagnostics | 3 / 0 | 9 / 3 | 2 / 2 | 6 / 0 | 0 / 0 | 6 / 1 | 45 / 23 | 5 / 0 | 2 / 1 | 30 / 12 | 9 / 2 |

(diesel's edit site is in a file whose diagnostics never arrive, so its 1-char edit latency is missing; its false errors
exclude the 973 configuration errors of the caveats.)

## Q4.3 False errors by root cause

Rover errors on files that `cargo check` compiles, without the diesel configuration errors and rayon's correct `E0554` (1,387 in total). Each
reproduction is a file of `repro/q4` (a crate that passes `cargo check --all-targets` and `cargo test --doc`; rust-analyzer
reports 0 errors on all of it) and lists the rover error it gets as a comment. Run them with
`cd rover/tools/qa/repro/q4 && python3 ../../repro.py --binary $CARGO_TARGET_DIR/release/rover-lsp . src/*.rs tests/*.rs`.

| # | Root cause | Errors (projects) | Reproduction | Task |
|---|---|---|---|---|
| A | **Doc tests: hidden `# include!("../doctest_setup.rs");` is not expanded**, so everything it declares (`establish_connection`, `schema`, the `diesel::prelude::*` imports: `Queryable`, `QueryResult`, ...) is unresolved; and **doc comments inside `macro_rules!` bodies** (templates completed by `#[$expr]`) are injected as they are, so prose and fence info strings become code | **1,178** (diesel 1,171, rayon 7) | `doctests.rs` | Q4F03 |
| B | **Built-in attributes reached by path or shadowed**: `#[::core::prelude::v1::derive(..)]` makes the item vanish (libc 0.2.191 declares *every* struct through `s! {}` with that attribute, so `libc::stat`, `timespec`, `rlimit` are unresolved); `#[std::prelude::v1::test]` is unresolved; an attribute macro named `test` from `#[macro_use] extern crate` (nushell's test harness) does not shadow the built-in `#[test]`, so its helper attributes `#[deps(..)]`, `#[exp(..)]` are unresolved | **72** (nushell 69, tokio 2, rayon 1) | `libc_struct.rs`, `tests/custom_test_attr.rs` | Q4F04 |
| C | **bitflags 2.x**: the inherent methods of the generated struct (`contains`, `insert`, `empty`, ...) are not found (hover on `m.contains` is empty) and its `|`/`LowerHex` impls are missing (`E0277 Self doesn't implement LowerHex`, `E0308` on `A \| B`); where `itertools` is a dependency the call falls back to `Itertools::contains(&mut self)` and reports `Cannot borrow immutable local variable as mutable` (helix 31 of them) | **52** (helix 41, nushell 10, diesel 1) | `bitflags2.rs` | Q4F05 |
| D | **Associated-type bounds and bindings are not used**: the bound on an associated type in its trait (`type Future: Future<Output = Result<..>>`, tower's `Service`), `IntoIterator::IntoIter`'s `Iterator<Item = Self::Item>`, a binding on a subtrait (`J: DoubleEndedIterator<Item = X> + ExactSizeIterator<Item = X>` ⇒ `J: Iterator<Item = X>`), a type parameter inferred only through `impl IntoIterator<IntoIter = I>`, and the `Output` bound by an `FnOnce(E) -> E2` supertrait (`E0191` on `dyn LayerFn<E, E2>`) | **8** (axum 6, regex 1, rayon 1) plus wrong types elsewhere | `assoc_bound_projection.rs`, `impl_into_iter.rs`, `fn_supertrait.rs` | Q4F06 |
| E | **Method and operator selection**: an inherent `&self` method of `T` loses against a by-value trait method on `&T` (`p.min()` → `Ord::min`); `!x` for `x: &bool` (`impl Not for &bool`) is `&bool`; `char::try_from(u8)` picks `TryFrom<u32>` instead of the blanket `TryFrom<U> where U: Into<T>` | **9** (nushell 4, regex 4, rayon 1) | `method_probe.rs` | Q4F07 |
| F | **Errors reported on the input of an attribute macro** instead of its expansion: diesel's `#[declare_sql_function] extern "SQL" { fn max<ST>(..); }` gets `Extern blocks must be unsafe`, `E0044`, `E0703`; `#[__diesel_public_if(..)]` field visibility (`E0616` in diesel_async) | **14** (diesel) | `attr_macro_input.rs` | Q4F08 |
| G | **`match x {}` on `core::convert::Infallible`** (an empty enum from another crate) is `E0004 Match must be exhaustive`; a local `enum Void {}` is fine | **5** (axum) | `empty_match.rs` | Q4F11 |
| H | **Parser: a brace-delimited macro call as method receiver in tail position** (`record! { .. }.into_value(span)`): `'.' unexpected` and the method is unresolved | **4** (nushell) | `brace_macro_method.rs` | Q4F12 |
| I | cfg on struct-literal fields and call arguments: two `#[cfg]`-exclusive initializers of one field are a `Duplicate field`; two cfg-exclusive call arguments are counted as two (`E0061`) (the Q3 `E0061` problem, still open) | 3 (regex 2, nushell 1) | `cfg_expr.rs` | – |
| J | Borrow checker: `Lines::next()` result treated as borrowing the iterator (`E0505` when moving the iterator afterwards); `v @ Pat { val, .. }` matched through a reference reported as `Use of moved value` | 2 (rayon, nushell) | `borrowck_lines.rs`, `binding_at.rs` | – |
| K | Not reduced: serde `TestTagged` alias (3, round 2), clap `ripgrep.rs` moved closure parameter (2, round 2), diesel `table!` columns in test modules of feature-gated files (23), diesel `aliasing/joins.rs` (1), nushell `Arc::make_mut(..).insert` (2) and `Cow` match `split` (3), helix `lsp::notification::DidChangeWatchedFiles::METHOD` in a pattern (2), `Vec::new()` + later `extend` (2), `response.map` (1), axum doc tests (a `#[derive(FromRef)]` state, `tower::limit` enabled only by a dev-dependency) (2) | 40 | `problems.rover.json` | – |

Rover is clean on the round-2 reproductions (`repro/q3`: only the deliberate `cfg_unix.rs`/`features.rs` hints;
`repro/diagnostics`: no error). Groups I–K (45 errors) are left for the next round; I and J have reductions.

## Q4.4 Robustness: hangs, timeouts, request errors, latency

**R1. diesel: trait selection that does not finish.** On diesel rover reported 7 diagnostics timeouts (60 s) on open,
40 request timeouts (30 s: 31 completions, 2 semantic tokens, 2 inlay hints, 2 hovers, 2 definitions, 1 signature help)
and 30 cancelled completions; opening the 59 sampled files took 11.5 min (rust-analyzer: 20 s), the whole run 78 min
(rust-analyzer 2.4 min). Two `eu-stack` dumps 5 s apart show a worker in a >256-frame recursion
`ImplLookup::select_without_confirm` → `select_candidate` → `can_evaluate_obligations` →
`FulfillmentContext::select_until_error` → `process_predicate` → `select_without_confirm` …, ending in
`RsInferenceContext::combine_types`/`combine_type_pairs` recursion. Reproduction `repro/q4_diesel` (diesel 2.4.1 from
crates.io, `sqlite`):

```rust
use diesel::SqliteConnection;
use diesel_migrations::{FileBasedMigrations, MigrationHarness};
pub fn migrate(conn: &mut SqliteConnection, migrations: FileBasedMigrations) {
    conn.run_pending_migrations(migrations).unwrap();   // diagnostics never published (600 s), hover times out
}
```

An empty file in the same crate gets its diagnostics within 1 s. Files in the diesel workspace with the same behaviour:
`connection/statement_cache/strategy.rs`, `query_builder/query_id.rs`, `diesel_derives/tests/{auto_type,multiconnection}.rs`,
`migrations_macros/src/lib.rs`, `examples/sqlite/getting_started_step_{2,3}/tests/*.rs`, and 49.6 s / 40 s for
`reexport_ambiguities.rs` / `transaction_manager.rs`.

**R2. Requests cancelled by a change that was sent before them.** 8 completions in axum (`connect_info.rs:395`,
`path/mod.rs:883`, `handler/mod.rs:441`, `routing/tests/nest.rs:176/269`, each both requests of the position), 30 in diesel,
and 6–9 semantic tokens / inlay hints / completion requests per project in the stress test (axum 6, serde 6, helix 9,
nushell 6) failed with `the request was cancelled by a change`. In every case the client sent the change *before* the
request and nothing after it until the response, so no newer document version existed. The Q3 problem 12, now
measurable: rust-analyzer never fails these. Not reproduced with `complete_after_edit.py` on a single file
(`axum connect_info.rs 394 25 11`: 0 of 3), so it needs the scoreboard's several open documents and the background
diagnostics they cause.

**R3. Latency on the 2,000-file nushell workspace.** After a 1-character edit in a string literal of
`nu-protocol/src/value/mod.rs` (7,220 lines) diagnostics take 407 ms p50 (rust-analyzer 161 ms); after a seeded error in
small files 272 ms (95 ms), up to 669 ms in `nu_plugin_polars` files of 50–200 lines, i.e. the cost follows the crate or
workspace, not the file. Completion p50 362 ms vs 212 ms (`src/main.rs:501` 1.5 s, `src/command.rs:1546` 1.1 s). First
diagnostics of a freshly opened file exceed 1 s for 25 of 68 nushell files (6.5 s `nu-cli/tests/completions/mod.rs`,
4.9 s `value/mod.rs`) and on large files of every project (helix `commands.rs` 5.4 s, serde `test_annotations.rs` 3.1 s,
ripgrep `flags/defs.rs` 2.2 s); "diagnostics of the loaded project" is 1.6× rust-analyzer's on aggregate and slower on all
eleven projects. Semantic tokens remain 1.5–2.4× slower (round 2's gap 1).

No crash, no panic during the scoreboard runs (0 on all eleven).

## Q4.5 Edit-loop stress

New script `rover/tools/qa/stress.py` (both servers, same seed): after loading, the six largest library files of the plan
are opened (baseline diagnostics), then 4 rounds × 6 files × 25 random small edits (inserting `{`, `}`, `"`, `'`, `;`,
`::`, newlines, `let `, `fn `, `//`, `/*`, ... or deleting 1–5 characters), 30% of them followed by a random hover,
definition, completion, semantic tokens, inlay hints or document symbols request and 15% by a diagnostics wait; then every
edit is undone and the restored file's diagnostics must equal the baseline. Then file operations next to the crate root
(create `q4_stress_a.rs` + `mod` declaration, rename to `q4_stress_b.rs`, delete; announced through
`workspace/didChangeWatchedFiles` and `didCreate/Rename/DeleteFiles`) and a Cargo.toml feature change (a probe file whose
type error disappears when `q4probe` is made a default feature and comes back when the manifest is reverted). Project files
are restored afterwards. Results `results/q4/stress.json`:

| | requests | errors | > 1 s | stale after undo | file ops | feature on / off (s) | panics | RSS start → end (MiB) |
|---|---:|---:|---:|---:|---|---|---:|---|
| ripgrep | 165 | 1 / 0 | 10 / 0 | 0 / 0 | ok | 2.1 / 2.1 vs 0.6 / 0.6 | 0 | 1,049 → 1,148 vs 1,293 → 2,487 |
| serde | 178 | 6 / 0 | 18 / 18 | 0 / 0 | **2 failed** | 2.1 / 2.1 vs 0.0 / 0.5 | **537** | 1,073 → 1,351 vs 1,203 → 2,938 |
| tokio | 181 | 2 / 0 | 4 / 10 | 0 / 0 | ok | 4.6 / 3.6 vs 1.6 / 1.2 | 0 | 1,734 → 2,199 vs 1,720 → 3,618 |
| clap | 189 | 0 / 0 | 21 / 0 | 0 / 0 | ok | 3.6 / 3.6 vs 0.6 / 1.0 | 0 | 2,347 → 2,482 vs 1,439 → 2,830 |
| rustlings-sol | 171 | 0 / 0 | 0 / 0 | 0 / 0 | ok | 2.1 / 2.1 vs 0.6 / 0.5 | 0 | 653 → 694 vs 936 → 1,308 |
| axum | 170 | 6 / 0 | 19 / 9 | 0 / 0 | ok | 2.9 / 3.1 vs 0.6 / 1.2 | 0 | 1,873 → 2,317 vs 2,144 → 3,614 |
| regex | 171 | 2 / 0 | 12 / 1 | 0 / 0 | ok | 2.1 / 2.1 vs 0.6 / 0.5 | 0 | 1,031 → 1,164 vs 1,234 → 2,643 |
| rayon | 160 | 1 / 0 | 13 / 9 | 0 / 0 | ok | 2.6 / 2.6 vs 0.6 / 1.2 | **6** | 1,789 → 1,990 vs 1,961 → 3,212 |
| nushell | 187 | 6 / 0 | 118 / 55 | 0 / 0 | ok | 13.1 / 9.1 vs 11.7 / 11.2 | 0 | 5,060 → 5,922 vs 7,599 → 13,244 |
| helix | 179 | 9 / 0 | 57 / 15 | 0 / 0 | ok | 3.6 / 3.6 vs 1.7 / 1.2 | **6** | 2,321 → 2,519 vs 2,407 → 4,337 |
| diesel (2 rounds) | 89 | 4 / 0 | 67 / 52 | **5** / 0 | ok | 6.6 / 6.6 vs 3.7 / 4.6 | 0 | 3,463 → 5,439 vs 3,445 → 10,189 |

(rover / rust-analyzer; diesel ran 2 rounds instead of 4.) Findings:

- **No stale diagnostics** after undo except on diesel (below), and file creation, rename, deletion and the Cargo.toml feature
  change are followed correctly (rover takes a steady 2–4 s for the manifest change vs 0.5–1.7 s; on nushell both ~10 s).
  serde's two file-operation "failures" are rover's `cargo check` on save (enabled by default, unlike the
  rust-analyzer configuration) finishing after the rename and leaving `file not found for module q4_stress_a` until the
  next save: expected behaviour, not counted.
- **Memory under edits is better than rust-analyzer's** everywhere (rover +40…+860 MiB, rust-analyzer +370…+5,600 MiB over
  the same edits; diesel +2.0 vs +6.7 GiB in two rounds).
- **549 stale-PSI panics** (`PsiNode(TRAIT_ITEM@.. stub) does not exist in the current file version`, `psi/element.rs:295`
  and `:276`): serde 537 (from `ParamEnv::build_for` → `TraitRef::flatten_hierarchy` → `where_clause` of a stub
  `RsTraitItem` in path-usage analysis), helix 6 (`derived_traits` → `query_attributes` of a stub `RsStructItem` in
  `ImplLookup::assemble_candidates_from_impls`), rayon 6 (`RsFunction::name` in the auto-import fix of the unresolved
  reference inspection). Round 2 had none because the scoreboard edits only touch string literals; Q1 problem 4 is back
  for edits that change the stub tree of one file while another open file's analysis holds stub-backed nodes of it.
  Deterministic reproduction (serde `0233d41`; 1 panic with 10 edits, 6 with 25, 9 with 2 × 25):

  ```
  python3 rover/tools/qa/stress.py --server rover --binary $CARGO_TARGET_DIR/release/rover-lsp --project /path/to/serde \
      --entry serde/src/lib.rs --open serde_core/src/de/mod.rs,serde/src/private/de.rs --rounds 1 --edits 10 \
      --out /tmp/out.json --log-dir /tmp/logs        # out.json: "panics": 1, "edit_log": the exact edits
  ```

  With a single open file (`serde_core/src/de/mod.rs`) or on a synthetic two-file crate with the same trait shapes it does
  not happen.
- **History-dependent warnings on diesel** (5 "stale" files after undo, `diesel_derives/src/{multiconnection,sql_function}.rs`,
  `diesel/src/sqlite/connection/raw.rs`): the baseline has "Binding `conn_backend` is never used" warnings for
  variables that are only used as `#conn_backend` inside `quote! { .. }`, which are false; after the edits and their
  undo some of them are gone and others ("Parameter `backend` is never used") appear. The unused-variable analysis of
  `quote!` interpolations depends on what was expanded before. Warnings only (not in the false-error counts); not
  reduced and not scheduled.
- Requests slower than 1 s: mostly diagnostics after an edit and semantic tokens on large files (nushell 118, helix 57,
  rust-analyzer 55 / 15), R3.

## Q4.6 Completion and navigation

Rover-only completion misses (rust-analyzer finds the item), beyond diesel's 31 positions whose completion timed out or was cancelled:
axum 2 (cancelled, R2), helix 2 (`text.line_to_char` on a ropey `Rope`, `selection.primary().put_cursor`), rayon 2 (the
nightly-only `rayon-demo` benches: `b.iter`, `test::Bencher`), and the round-2 trio (serde `state.end()`, tokio
`is_terminated`, clap `Self::raw`). Rust-analyzer-only goto: tokio `is_terminated` (as before). Ranking with one typed
character is behind on the new projects (top-1: axum 55 / 57%, regex 51 / 55%, rayon 50 / 56%, nushell 40 / 52%), ahead
on ripgrep, tokio, clap and helix. Go-to-definition targets agree on 97% of positions both servers answer.

## Q4.7 Prioritized problems and fix tasks

`rover/plan/qa_tasks.json`, most impactful first; every task has a reproduction and an acceptance check (a regression
test in `rover-tests` plus the reproduction passing):

| Task | Problem | Impact (this run) |
|---|---|---|
| Q4F01 | Trait selection recursion on diesel (R1) | diesel unusable: diagnostics never arrive, 77 request errors, completion recall 24% |
| Q4F02 | Stale stub-backed PSI after syntax-breaking edits | 549 panics in the stress test (serde, helix, rayon); results of the affected analysis lost |
| Q4F03 | Doc tests: `include!` in hidden lines, doc comments inside `macro_rules!` bodies (A) | 1,178 false errors (85% of all) |
| Q4F04 | Built-in attributes by path (`::core::prelude::v1::derive`, `std::prelude::v1::test`) and shadowing by `#[macro_use]` attribute macros (B) | 72 false errors; every `libc` struct unresolved |
| Q4F05 | bitflags 2.x generated methods and impls (C) | 52 false errors (helix, nushell) and no completion/hover on flags |
| Q4F06 | Associated-type bounds/bindings: trait-declared bounds, `IntoIterator`, subtrait bindings, `impl Trait<Assoc = I>` inference, `Fn` sugar supertraits (D) | 8 false errors; wrong types in tower/`Service` and iterator code |
| Q4F07 | Method and operator selection on references (E) | 9 false errors |
| Q4F08 | Diagnostics on attribute-macro inputs (F) | 14 false errors |
| Q4F09 | Requests cancelled by an earlier change (R2) | 38 failed scoreboard requests (axum 8, diesel 30), 33 in the stress test |
| Q4F10 | Edit-to-diagnostics, first-open diagnostics and completion latency on large workspaces (R3) | nushell 2.5–2.9× slower than rust-analyzer after edits; loaded-project diagnostics 1.6× on all projects |
| Q4F11 | Empty `match` on `Infallible` (G) | 5 false errors (every `match err {}` of tower code) |
| Q4F12 | Brace macro call as method receiver (H) | 4 parser errors, broken highlighting after them |

Left for later: groups I–K of Q4.3 (45 errors), the history-dependent `quote!` warnings (Q4.5), semantic tokens latency (round 2 gap 1), ranking on the new projects
(Q4.6), rover's 2–4 s manifest reload.

## Q4.8 Repeating the round 4 run

```
W=/tmp/$(basename $(git rev-parse --show-toplevel))-q4      # slot-named work directory
bash rover/tools/bench/scoreboard.sh --workdir $W --replan --all   # clones, checks, plans and runs all 11 projects (one at a time: ~4 h)
python3 rover/tools/bench/problems.py $W/bench-full --json OUT.json          # every false error / slow request / request error
python3 rover/tools/qa/stress.py --server rover --binary $W/rover-lsp-bench --plan $W/bench-full/NAME.plan.json \
    --out NAME.rover.json --log-dir $W/stress-logs                           # edit-loop stress, per project and server
python3 rover/tools/qa/panics.py $W/stress-logs
cd rover/tools/qa/repro/q4 && python3 ../../repro.py --binary $CARGO_TARGET_DIR/release/rover-lsp . src/*.rs tests/*.rs
cd rover/tools/qa/repro/q4_diesel && python3 ../../repro.py --binary $CARGO_TARGET_DIR/release/rover-lsp . src/lib.rs   # waits 60 s, then "0 diagnostics"
python3 rover/tools/qa/complete_after_edit.py --binary ... PROJECT FILE LINE COL LEN                                # R2 probe
```

This run used three concurrent lanes of `bench.py prepare`/`run` (rover then rust-analyzer per project) to fit in
about two hours; `scoreboard.sh` runs them sequentially. `bench.py run` now also records requests slower than 1 s (`slow`,
including first-open diagnostics) and the site and message of every request error (`error_details`), and keeps up to 40
error examples per precision file.


# User projects QA (U3, 2026-12-14)

The project owner uses the Zed fork on their own Rust projects; copies (without `target/` and `.git`) are in
`~/userqa/oss`. This round measures rover-lsp against rust-analyzer on twenty of them, checks which files get no analysis
at all, clusters the problems by root cause with synthetic reproductions, and plans the fixes in
`rover/plan/user_qa_tasks.json` (`U3F01`–`U3F09`). Nothing was fixed. The projects are private: no source from them is in the
repository; the reproductions are synthetic and the numbers below are aggregates.

Setup: release `rover-lsp` of HEAD `988254cd5f` (the QA round 4 commit) against rust-analyzer 1.100.1 (`20ddd01`), both with
default settings (rust-analyzer `checkOnSave: false`), stable rustc/cargo 1.100.1. Projects with a `rust-toolchain.toml` ran
with that toolchain (moss: nightly 1.102, nrf-802154: 1.94.1, servo: 1.99.1; they were installed for the run). Four projects
at a time (one server per project at a time) on the 96-CPU host, load average 10–35; compare ratios, not absolute times.
Kept in the repository: `rover/tools/bench/results/2026-12-14-u3.{json,md}` (the scoreboard, all metrics per project with a
winner), `rover/tools/qa/results/u3/summary.json` (inventory, false errors per cluster, request errors, `::new`/`::default`
positions and file coverage per project; no paths or source), and the reproductions `rover/tools/qa/repro/u3*`.

New and changed tools (all in `rover/tools`):

- `bench/bench.py prepare --ctors N` adds N `Type::new`/`Type::default` path positions (category `ctor`) to the sampled
  positions; the completion step deletes the name after `::`, completes, types one character and completes again.
- `qa/coverage.py`: opens up to 3 `.rs` files per manifest root (every directory with a `Cargo.toml` under the opened
  directory, nested workspaces included) and probes whether they are analyzed: go to definition on the crate name of the first
  `use` of another crate, else on the first prelude name (`Some`, `Vec`, ...), else hover on the first `fn` name. Also records
  rover's `fileNotInCargoProject` banner and both servers' detached-file diagnostics.
- `qa/load_status.py`: the server status messages and banners while loading, and whether a file is analyzed; `--strict`
  fails when nothing is analyzed while the server reports a healthy project.
- `qa/edit_latency.py`: edit-to-diagnostics latency of one position (`--max-p50`, `--compare ... --max-ratio` as acceptance checks).
- `qa/repro.py --strict --expect NAME` now also fails when an expected completion label is missing.
- `bench/userqa.sh`: the whole run (copy, `cargo check`, plan, both servers, coverage) with N lanes.

## U3.1 Inventory

42 directories, 30 of them with a `Cargo.toml`. `cargo check --workspace` with default features:

| Result | Projects |
|---|---|
| compiles (benchmarked) | alacritty (one binary asset missing from the copy, replaced by a 1×1 PNG), axum, clap, ext4plus, gpuacp, graphbot, libffi-rs (builds the bundled C library), memchr, moonstone, moss (pinned nightly, `build.target = aarch64-unknown-none-softfloat`; `usertest`, a std binary for aarch64 Linux, excluded), mwbot, nrf-802154 (pinned 1.94, `build.target = thumbv7em-none-eabi`), nrf70-rs (`thumbv8m.main-none-eabihf`), oort_client (its build script needs `target/`), swiss-iroh, tracing, typst, virtio-drivers |
| compiles partly (benchmarked on the compiled files) | servo (pinned 1.99.1; 1,576 of 1,730 workspace files compile; `servoshell`/`libservo` need the GStreamer and libudev system libraries, two images were missing from the copy), slint (the linuxkms backend needs libudev, so it and the crates above it, `i-slint-backend-selector` and the `slint` facade, fail, as does `slint-lsp` (an image missing from the copy); compiler, core, renderers and the other backends compile) |
| does not compile (coverage only) | nrf-sdc (default features select no chip/architecture, the build scripts panic), rplug (broken manifest: a path dependency's package was renamed), githere (Tauri: GTK/WebKit system libraries), searchx (its dependency `milli` fails on rustc 1.100 with E0605), prontus (no root manifest: `crates/` is the workspace, `ui/src-tauri` and `extensions/*` are separate) |
| single-file crates (coverage only) | btrfsplus, lwext4-rs, poker_ai |
| skipped | mozjs (SpiderMonkey C++ build), servo-media (GStreamer) |
| no Rust | chess_rl, mcp_sandbox, moss-image, o_key, pi, primer-solid, pronto-source, prontum, servo-book, slop-code-bench, tests, unc_tts |

Nested or multi-workspace layouts: axum (`examples/` is its own workspace), gpuacp (independent workspaces under `ai_vendor/`),
memchr (`benchmarks/`, `fuzz/`), oort_client (nested `oort3` workspace), slint (demos and examples outside the workspace),
virtio-drivers (one workspace per example), prontus. Embedded / `no_std`: moss, nrf-802154, nrf-sdc, nrf70-rs, virtio-drivers.
Big: servo, typst, slint. Plans use the scoreboard sizes (51 positions + 12 `ctor` positions, 15 reference targets, 10 symbol
queries, 10 seeded errors, ≤150 precision files).

## U3.2 Headline

Aggregate over the twenty benchmarked projects (`results/2026-12-14-u3.md`): **rover 24 wins, rust-analyzer 15, ties 19**.

| | rover | rust-analyzer |
|---|---:|---:|
| ready (geomean) | **2.82 s** | 4.98 s |
| diagnostics of the loaded project (geomean) | 9.28 s | **5.60 s** |
| peak RSS (geomean) | **2,115 MiB** | 2,650 MiB |
| completion recall / top-1 with one character | **92.3%** / 63.8% | 87.0% / **65.1%** |
| `::new` / `::default` positions offered / first after one character | **205 / 204 of 215** | 186 / 195 |
| go-to-definition present / hover shows a type | **94.7% / 94.4%** | 93.2% / 93.7% |
| seeded errors reported at the right range | **76.1%** | 58.0% |
| false errors on compiling code | **2,999** in 271 of 1,290 files (6.6 per 1k lines) | 4 in 3 files |
| request errors | **54** (46 cancelled by a change, 8 completion panics) | 9 (servo timeouts) |
| requests or first-open diagnostics > 1 s | 219 (servo 135, slint 50) | 56 |
| panics / crashes | 9 (virtio-drivers) / 0 | 0 / 0 |
| edit-to-diagnostics p50, 1-char edit (pooled) | **45 ms** | 75 ms |
| files analyzed when opened (coverage, 28 directories, 572 files) | 384 | 343 |

Readout: on most of the owner's projects rover is as good as or better than rust-analyzer in navigation, completion recall,
startup and memory, and `::new`/`::default` completion works on real code (U2's report was not reproduced on these
positions; the remaining misses are `Self::` in trait impls, U3F08). Three things make it look broken on specific projects:
**typst** (1,589 false errors from one escaping bug, and 2.6 s per keystroke in files with attribute macros), the
**embedded no_std crates with `std` unit tests** (moss, virtio-drivers: 356 false errors), and **servo** (completion 5×
and edit-to-diagnostics 4× slower than rust-analyzer). bitflags 2 (Q4F05, still open) is the largest family across projects
(918 errors in seven of them). A failed `cargo metadata` (missing pinned toolchain, broken manifest) leaves rover silently
empty.

## U3.3 Per project (rover / rust-analyzer)

"Files analyzed" is `coverage.py` (probed files that resolve). `::new`/`::default` recall is over the 12 `ctor` positions
(fewer where a project has fewer).

| Project | ready (s) | project diagnostics (s) | peak RSS (MiB) | completion recall / top-1 (%) | `::new`/`::default` recall (%) | edit→diagnostics p50 (ms) | completion p50 (ms) | false errors (files) | request errors | requests > 1 s | panics | files analyzed (coverage) |
|---|---|---|---|---|---|---|---|---|---|---|---|---|
| alacritty | 2.6 / 5.3 | 9.0 / 6.2 | 2,261 / 2,547 | 97/73 / 95/79 | 100 / 92 | 44 / 97 | 52 / 72 | 364 (23) / 0 | 0 / 0 | 4 / 0 | 0 / 0 | 10/10 / 10/10 |
| axum | 3.1 / 5.3 | 8.5 / 5.4 | 2,388 / 3,236 | 87/59 / 56/57 | 100 / 42 | 33 / 56 | 57 / 90 | 13 (9) / 0 | 5 / 0 | 5 / 1 | 0 / 0 | 7/60 / 5/60 |
| clap | 3.5 / 3.5 | 8.2 / 3.8 | 2,941 / 2,331 | 92/60 / 84/56 | 100 / 92 | 27 / 44 | 50 / 92 | 1 (1) / 0 | 0 / 0 | 7 / 0 | 0 / 0 | 20/21 / 20/21 |
| ext4plus | 1.8 / 4.1 | 8.0 / 5.2 | 1,846 / 2,216 | 86/65 / 84/59 | 92 / 100 | 66 / 597 | 53 / 75 | 126 (20) / 0 | 14 / 0 | 2 / 0 | 0 / 0 | 5/6 / 5/6 |
| gpuacp | 5.7 / 9.0 | 15.2 / 9.8 | 3,156 / 3,629 | 93/57 / 100/67 | 100 / 100 | 90 / 45 | 104 / 82 | 0 (0) / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 5/47 / 3/47 |
| graphbot | 5.9 / 5.3 | 13.0 / 6.1 | 2,639 / 3,438 | 98/72 / 84/61 | 100 / 75 | 450 / 135 | 115 / 108 | 0 (0) / 0 | 0 / 0 | 1 / 9 | 0 / 0 | 6/6 / 6/6 |
| libffi-rs | 5.7 / 2.9 | 10.0 / 3.0 | 935 / 1,220 | 98/69 / 98/72 | 92 / 100 | 42 / 124 | 14 / 23 | 1 (1) / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 6/6 / 6/6 |
| memchr | 0.8 / 3.3 | 4.7 / 3.3 | 985 / 1,230 | 95/64 / 81/56 | 100 / 75 | 14 / 15 | 20 / 18 | 0 (0) / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 4/16 / 2/16 |
| moonstone | 0.8 / 3.4 | 4.9 / 4.0 | 901 / 1,125 | 100/79 / 86/79 | 100 / 75 | 24 / 14 | 17 / 22 | 0 (0) / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 5/5 / 5/5 |
| moss | 1.7 / 5.0 | 6.9 / 5.8 | 1,780 / 2,689 | 98/69 / 95/63 | 92 / 92 | 18 / 52 | 39 / 73 | 438 (56) / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 10/10 / 10/10 |
| mwbot | 2.6 / 5.0 | 8.8 / 6.2 | 2,107 / 2,736 | 98/68 / 95/68 | 100 / 75 | 66 / 89 | 60 / 66 | 43 (2) / 0 | 0 / 0 | 3 / 1 | 0 / 0 | 22/23 / 22/23 |
| nrf-802154 | 5.2 / 4.2 | 9.9 / 4.2 | 2,239 / 2,442 | 90/52 / 77/61 | 100 / 67 | 42 / 55 | 36 / 54 | 1 (1) / 0 | 7 / 0 | 0 / 0 | 0 / 0 | 10/11 / 10/11 |
| nrf70-rs | 1.2 / 2.3 | 5.2 / 2.8 | 1,112 / 1,140 | 96/65 / 85/67 | 100 / 100 | 34 / 22 | 19 / 22 | 0 (0) / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 5/6 / 5/6 |
| oort_client | 0.9 / 2.8 | 4.5 / 3.8 | 963 / 1,305 | 97/73 / 98/61 | 100 / 100 | 16 / 18 | 22 / 31 | 0 (0) / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 14/46 / 3/46 |
| servo | 10.4 / 26.9 | 36.5 / 26.9 | 8,845 / 10,946 | 93/64 / 98/57 | 100 / 100 | 2115 / 475 | 1336 / 267 | 115 (24) / 0 | 2 / 9 | 135 / 31 | 0 / 0 | 56/57 / 53/57 |
| slint | 13.5 / 14.9 | 30.0 / 15.7 | 8,737 / 8,655 | 79/51 / 71/52 | 83 / 83 | 715 / 202 | 383 / 162 | 61 (12) / 1 | 8 / 0 | 50 / 11 | 0 / 0 | 37/60 / 23/60 |
| swiss-iroh | 3.8 / 5.9 | 10.5 / 6.7 | 2,530 / 2,857 | 98/68 / 85/65 | 100 / 100 | 489 / 411 | 151 / 136 | 0 (0) / 0 | 0 / 0 | 0 / 0 | 0 / 0 | 3/3 / 3/3 |
| tracing | 3.8 / 4.1 | 9.6 / 4.6 | 2,750 / 6,914 | 97/73 / 87/75 | 100 / 92 | 97 / 32 | 49 / 50 | 18 (6) / 0 | 0 / 0 | 1 / 3 | 0 / 0 | 41/45 / 39/45 |
| typst | 3.7 / 6.3 | 11.7 / 7.0 | 2,882 / 4,434 | 82/50 / 86/76 | 92 / 83 | 2650 / 96 | 78 / 89 | 1,589 (97) / 3 | 10 / 0 | 10 / 0 | 0 / 0 | 56/56 / 56/56 |
| virtio-drivers | 0.8 / 3.5 | 5.5 / 4.0 | 1,134 / 1,465 | 77/53 / 98/79 | 67 / 100 | 42 / 109 | 33 / 55 | 229 (19) / 0 | 8 / 0 | 1 / 0 | 9 / 0 | 6/16 / 3/16 |

## U3.4 False errors by root cause

Rover errors on files that `cargo check` compiled (2,999; rust-analyzer: 4). Counts are attributed from the error examples
(up to 40 per file) and are approximate. Reproductions are synthetic crates under `rover/tools/qa/repro/` (they pass
`cargo check`/`cargo test`; rust-analyzer reports no error on them): run with
`cd rover/tools/qa/repro/u3 && python3 ../../repro.py --binary $CARGO_TARGET_DIR/release/rover-lsp . src/*.rs`.

| # | Root cause | Errors (projects) | Reproduction | Task |
|---|---|---|---|---|
| A | **Doc comments are lowered to `#[doc = "..."]` for proc macros without escaping backslashes** (`escape_rust_into` escapes quotes but not `\`), so the token stream of every item whose doc contains a backslash is malformed, the proc-macro server rejects it ("unsupported proc macro punctuation character '['"), and the failed attribute macro makes the item vanish. typst writes Typst markup (`\` line breaks, `\"` escapes) in the docs of nearly every `#[ty]`/`#[elem]`/`#[func]`/`#[scope]` item, so its core types are unresolved everywhere | **≈1,120–1,390** (typst; removing only trailing backslashes from the copy's docs left 472 of 1,589) | `u3/src/attr_doc_backslash.rs` | U3F01 |
| B | bitflags 2.x generated methods and operator/`fmt` impls (`contains`, `insert`, `empty`, `\|` as `NonZero<..>`, `LowerHex`); same as Q4 group C, now also on bitflags 2.9–2.13 in alacritty, ext4plus, moss, mwbot, servo, virtio-drivers | **918** (alacritty 348, moss 160, virtio 145, ext4plus 124, servo 95, mwbot 43, slint 3) | `q4/src/bitflags2.rs` | Q4F05 |
| C | **`#![cfg_attr(not(test), no_std)]` crates: `std` is not in scope of the `#[cfg(test)]` code rover analyzes** (`std`, `Mutex`, `HashMap`, `thread`, `vec!`, `println!` unresolved; lost `Deref` impls cascade into wrong method resolution and E0061) | **≈356** (moss 272, virtio-drivers 84) | `u3_nostd/src/lib.rs` | U3F02 |
| D | Errors on the input of an attribute macro instead of its expansion (typst: `args`/`engine` in `#[parse(..)]` helper attributes, `type X;` in `#[scope] impl`, Typst code in ```` ``` ```` blocks of field docs that the macro consumes); Q4 group F | ≈140 (typst) | `q4/src/attr_macro_input.rs` | Q4F08 |
| E | **Parser: outer attributes on struct pattern fields** (`let S { a, #[cfg(..)] b } = ..`) | **62** (typst-cli) | `u3/src/cfg_field_pattern.rs` | U3F06 |
| F | Doc tests of slint (`vtable` crate doc tests with `#[vtable]`, `slint!` components in doc tests): not reduced | 45 (slint) | – | – |
| G | **`#[cfg]`-disabled function parameters and call arguments counted** (E0061, shifted E0308); Q4 group I is the same family | **24** (alacritty 12, slint 12) | `u3/src/cfg_params_args.rs`, `q4/src/cfg_expr.rs` | U3F07 |
| H | Q4 known: `match` on `Infallible` (F11), `dyn` with `Output` from an `Fn` supertrait (F06), libc structs (F04) | 14 (axum 8, tracing 5, moss 1) | `q4/src/*` | Q4F04/F06/F11 |
| I | **Supertrait bound of an impl for `dyn Trait + 'static`** not satisfied by the impl for the same type (tracing-core's sealed `Value`) | 4 (tracing) | `u3/src/dyn_static_impl.rs` | U3F09 |
| J | Not reduced: servo `#[async_recursion]` lifetimes (E0261), `self` in a macro-generated method (E0424), E0107 on type aliases, a `JSTraceable` derive bound; tracing doc tests (E0381 around `async {}` in hidden lines) and an intra-doc link `[Option<Filter>]` (E0107); nrf-802154 a `no_run` doc test that never compiles for the cross target; clap/alacritty/moss moved-value false positives | 49 | `summary.json` | – |

## U3.5 Latency and robustness

- **typst, edits inside attribute-macro items (U3F03).** A one-character edit in a string literal of a 2,800-line
  `typst-library` file takes 2.5–2.9 s until diagnostics (rust-analyzer 96 ms), with or without problem A. Thread dumps: the
  diagnostics job (`edited_item_annotations` → `is_attribute_macro_call` → `file_cached_data` →
  `find_file_inclusion_points_for`) waits for `DefMapsBuilder::build` of the whole crate after every keystroke, because the
  edited `impl` is the input of typst's `#[scope]` attribute. `repro/u3_attr_edit/generate.py` reproduces it: the same edit takes
  12 ms in a plain `impl` and 134 ms under an identity attribute macro in a crate of 6,400 such items (rust-analyzer 10 / 11 ms),
  growing with the crate.
- **servo, re-inference after an edit (U3F05).** Completion p50 1,336 ms (rust-analyzer 267), 81 completions > 1 s;
  edit-to-diagnostics 2,115 ms (475), after a seeded error 1,208 ms (177); first-open diagnostics up to 38 s (rust-analyzer
  5.9 s). Completion in a 280-line function takes 60 ms while the file is unchanged and 2.7 s after any edit (also a net-zero
  one): the whole function is re-inferred, with the time in impl lookup (`find_potential_impls_in_def_map_of` collecting a fresh
  impl vector per query over every crate's `ImplsDefMap`), candidate assembly and the borrow checker. slint (715 / 202 ms),
  graphbot (450 / 135) and swiss-iroh (489 / 411) show the same per-function cost on large `async`/`tracing`-macro functions.
  `repro/u3_infer_scale/generate.py`: 300 statements over 40,000 impls, 1,612 ms vs 527 ms, linear in the statements.
- **slint**: semantic tokens of a 6,000-line `quote!`-heavy code generator file 12.0 s (rust-analyzer 2.8 s), its first-open
  diagnostics 20.8 s (5.6 s); diagnostics of the loaded project 30 s (15.7 s). Not reduced; left with Q4F10.
- **Request errors**: 46 completions "cancelled by a change" (ext4plus 14, typst 10, slint 8, nrf-802154 7, axum 5, servo 2),
  Q4F09. 8 completion errors and 9 panics in virtio-drivers: `PsiNode(ENUM_ITEM .. stub) does not exist in the current file
  version` from `derived_traits` → `query_attributes` in `ImplLookup::assemble_candidates_from_impls` during completion after
  deleting an identifier: the Q4F02 stale-PSI signature, here deterministic in a plain completion run (bench plan positions in
  `src/device/blk.rs`, `gpu.rs`), useful as a second reproduction for Q4F02.
- **Silent project load failure (U3F04).** When `cargo metadata` fails, rover reports health ok, "Loaded 1 Cargo project(s),
  0 files", no banner, and analyzes nothing. Seen with rplug's broken manifest (rust-analyzer retries without dependencies and
  analyzes the workspace, with a warning) and with every project whose pinned toolchain is not installed (before installing
  1.94/1.99.1 nrf-802154 and servo loaded nothing: completion recall 24% vs 77%; rover also drops an explicit
  `RUSTUP_TOOLCHAIN` override for such directories, which rust-analyzer honours; rust-analyzer reports "Failed to load
  workspaces" when there is no usable toolchain). `repro/u3_metadata/{broken_manifest,missing_toolchain}` with `load_status.py`.
- No crash. Memory: rover's peak is lower on 17 of 20 projects (servo 8.8 vs 10.9 GiB, tracing 2.7 vs 6.9 GiB), higher on clap
  (2.9 vs 2.3 GiB); slint and nrf70-rs are even.

## U3.6 Completion

`::new`/`::default` positions (215 sampled `Type::new`/`Type::default` paths): rover offers the item at 205 (rust-analyzer
186) and ranks it first after one typed character at 204 (195). The misses: `Self::new()` inside `impl Default for X`
(libffi-rs, moss, nrf70-rs: rover offers only the trait's `default`, U3F08), `State::new` in virtio-drivers test code (C),
one cancelled request (ext4plus) and typst/slint generated types (A). Rover-only misses over all categories (49 of 1,161
positions): `Self::` paths in trait impls (mwbot, oort_client, typst; U3F08), test code of no_std crates (C), cancelled requests
(Q4F09), typst items lost to A, a path inside a `matches!` pattern (slint), a method on the result of `write!` into a `String`
(slint), a match-guard binding of an `io::Error` (swiss-iroh; the synthetic version works), `tracing-mock`'s `expect::` module
in a test. Ranking: top-1 63.8% vs 65.1% (typst 50 / 76% because of A, virtio 53 / 79% because of C); top-5 85.6% vs 86.6%.

## U3.7 Files without analysis

`coverage.py` over the 28 directories (572 probed files): rover analyzes 384, rust-analyzer 343. Both miss whole nested
workspaces that are not members of the opened one: axum `examples/` (rover 7 of 60 files, rust-analyzer 5), gpuacp `ai_vendor/`
(5 / 3 of 47), memchr `benchmarks/` and `fuzz/` (4 / 2 of 16), oort_client (14 / 3 of 46), slint demos/examples (37 / 23 of 60),
virtio-drivers examples (6 / 3 of 16), prontus `ui/src-tauri` and `extensions/*` (33 / 33 of 38). Rust-analyzer marks such
files with its `unlinked-file` warning; **rover shows nothing for most of them** (axum: 2 of 53 unanalyzed files get the
detached-file warning, slint 0 of 23, and the `fileNotInCargoProject` banner fires only for prontus's 4 files outside any
manifest), so the user cannot tell why there is no analysis. This is task U1's discovery of nested workspaces; when it lands,
`coverage.py` on these directories is its measure, and any file it still cannot load must get the banner. Within loaded
workspaces both servers analyze everything except files outside the module tree (clap, ext4plus, mwbot, tracing: 1–4 files
each, correctly flagged by both).

## U3.8 Fix tasks

`rover/plan/user_qa_tasks.json`, most impactful first; each has a reproduction and an acceptance check (a regression test in
`rover-tests` plus the reproduction passing `repro.py --strict`, `load_status.py --strict` or `edit_latency.py`):

| Task | Problem | Impact (this run) |
|---|---|---|
| U3F01 | Doc comments lowered for proc macros without escaping `\`; failed attribute macros drop the item (A) | typst: ≈1,120–1,390 false errors, core types unresolved |
| U3F02 | `std` missing in `#[cfg(test)]` code of `cfg_attr(not(test), no_std)` crates (C) | ≈356 false errors (moss, virtio-drivers), completion recall 77% on virtio |
| U3F03 | Edits inside attribute-macro items rebuild the crate's DefMaps on the diagnostics path | typst 2.6 s per keystroke (27× rust-analyzer) |
| U3F04 | Failing `cargo metadata` (broken manifest, missing pinned toolchain) leaves a silently empty project | whole projects without analysis and without a message |
| U3F05 | Re-inference of a long function after an edit (impl lookup cost) | servo completion 5×, edit-to-diagnostics 4.4× rust-analyzer; slint, graphbot 3× |
| U3F06 | Parser: attributes on struct pattern fields (E) | 62 errors in typst-cli, broken highlighting |
| U3F07 | `#[cfg]`-disabled parameters and arguments counted (G, with Q4 group I) | 24 errors (alacritty, slint) + Q4's 3 |
| U3F08 | `Self::` completion in a trait impl offers only trait items | most common rover-only completion miss (6 projects) |
| U3F09 | Supertrait bound of impls for `dyn Trait + 'static` (I) | 4 errors in tracing-core (every tracing user) |

Already planned elsewhere: bitflags 2 (Q4F05, 918 errors here, the largest family), attribute-macro input diagnostics (Q4F08),
stale-PSI panics (Q4F02, virtio-drivers is a deterministic case), cancelled requests (Q4F09), large-workspace latency and the
slint semantic tokens (Q4F10), nested workspaces and embedded target configuration (U1), `::default` completion (U2). Left
for later: slint doc tests (F), group J, semantic tokens on `quote!`-heavy files.

## U3.9 Repeating the run

```
W=/tmp/$(basename $(git rev-parse --show-toplevel))-userqa
rover/tools/bench/userqa.sh --workdir $W --lanes 4            # all twenty projects, ~1.5 h (servo alone ~45 min)
python3 rover/tools/bench/report.py --runs $W/runs --meta META.json --json OUT.json --markdown OUT.md   # META: see scoreboard.sh
python3 rover/tools/bench/problems.py $W/runs                  # every false error, slow request and request error
python3 rover/tools/qa/panics.py $W/runs/logs
for d in nrf-sdc rplug githere searchx prontus; do             # coverage-only directories
    python3 rover/tools/qa/coverage.py --server rover --binary $W/rover-lsp --project $W/ws/$d --out $W/cov/$d.rover.json --log-dir $W/runs/logs
done
cd rover/tools/qa/repro/u3 && python3 ../../repro.py --binary $CARGO_TARGET_DIR/release/rover-lsp . src/*.rs
```

Install the pinned toolchains first (`rustup toolchain install 1.94 1.99.1 nightly --profile minimal -c rust-src`, plus the
`thumbv7em-none-eabi(hf)`, `thumbv8m.main-none-eabihf` and `aarch64-unknown-none-softfloat` targets), otherwise rover loads
nothing for those projects (U3F04). The plans sample the owner's code; keep them and the raw runs outside the repository.

# User report: nested embedded workspace

**Report.** The project owner opened a private embedded repository (macOS, release build) and got no completion, hover, goto or
diagnostics in the firmware crates. The repository root is a Cargo workspace (host-side protocol crates and sensor drivers).
Nested inside it, and not a member of it, are independent workspaces: `e5/m55-he` (members `hal`, `he-daemon`, `pac`;
edition 2024, resolver 3) with `.cargo/config.toml` setting `build.target = "thumbv8m.main-none-eabihf"` (no_std, cortex-m,
embassy, a 7.4 MB generated PAC, `build.rs` + `memory.x`), `e5/a32` (host), and `mcu` (a package with an empty `[workspace]`,
the same target, target rustflags, `[env]` and a `rust-toolchain.toml`). Zed's log showed one loaded Cargo project.

## Findings

1. **Discovery.** `ProjectModel::load` only attached `Cargo.toml` of a workspace folder (or of its direct subdirectories when the
   folder had none), and nothing ever attached a project for an opened file outside the loaded ones. The nested workspaces were
   never loaded: their files belonged to no crate, so every feature returned nothing. rust-analyzer behaves the same way here
   (same session: no completion, hover or goto, no diagnostics published for the nested files).
2. **A failing workspace looked like success.** In the copy we received, `cargo metadata` of the root workspace fails
   (`library target names cannot contain hyphens` in one member; every toolchain from 1.90 to 1.100 rejects it). The server still
   reported `Loaded 1 Cargo project(s), 0 files` with health `ok`, and the reason was nowhere.
3. **All projects of a sync wait for the slowest.** The projects attached together are synced one after the other and published
   at the end; `mcu` fetches a git dependency (96 s here), which would have held back the firmware workspace.
4. **Target config** was mostly handled already (ported from intellij-rust): `cargo config get` gives `build.target` and `[env]`,
   `cargo metadata --filter-platform <target>`, and `cargo rustc -- --print cfg` honours the target and its rustflags. The fallback
   for when `cargo rustc` fails (older Cargo, several targets) used host cfgs except for `.json` targets.
5. **The full stdlib for bare-metal targets.** Every package got `std`, `proc_macro` and `test` as implicit dependencies.
   `#![no_std]` keeps `std` out of the extern prelude, but `extern crate std;` resolved and the std crates were analysed for a
   target that has none.
6. **False positive:** `use panic_halt as _;` was reported as an unused import. rustc doesn't report `use <extern crate> as _`
   (it links the crate), only underscore imports of other items.

## Changes

- `rover-cargo/src/project/model/workspace_discovery.rs`: Cargo's workspace-root lookup without running Cargo (`[workspace]`,
  `package.workspace`, the closest ancestor `[workspace]` whose `exclude` doesn't exclude the package), and
  `discover_workspaces(root)`: the folder's manifest plus the roots of independent workspaces and standalone packages below it
  (depth ≤ 4, ≤ 20,000 entries, skipping hidden directories, `target`, `node_modules`). Packages Cargo would put into an
  enclosing workspace are not separate projects.
- `ProjectModel` (`rover-lsp/src/engine/project.rs`): loads the folder's projects as one batch and every nested workspace on its
  own, so a slow or failing one doesn't hold back the others; on `didOpen` (new `EngineHooks::did_open`), loads the workspace of
  the file's package unless a loaded project contains the package. Only files inside a workspace folder start a project, and
  never files in the Cargo registry, git checkouts, the sysroot or a `target/` below the folder: a project outside the folders
  would be detached again by the next `didChangeWorkspaceFolders` anyway. New option `cargo.discoverWorkspaces` (default
  `true`) turns both off.
- serverStatus reports every project: `Loaded 4 Cargo project(s), 6588 files: sensortag-v2 failed: Failed to run Cargo: library
  target names cannot contain hyphens: alif-proto; a32 (1 member); m55-he (thumbv8m.main-none-eabihf, 3 members); mcu
  (thumbv8m.main-none-eabihf, 1 member)`, health `warning` when one failed, not quiescent while more are loading
  (`…, loading 2 more`). The failure reason now carries Cargo's root cause (also shown in the Cargo projects view).
- cfg fallback: `rustc --print cfg --target <build.target>` with the cfg-affecting flags (`--cfg`, `-C target-cpu`,
  `-C target-feature`) of `CARGO_ENCODED_RUSTFLAGS` / `RUSTFLAGS` / `target.<triple>.rustflags` / `build.rustflags`
  (`CargoConfig` keeps the rustflags of `cargo config get`).
- Bare-metal targets (`target_os = "none"`): packages compiled for the target (members and their normal/dev dependencies, not
  proc macros or build dependencies) get only `core` and `alloc` from the stdlib; `std`, `proc_macro` and `test` stay available to
  their build scripts, and proc macros and build dependencies keep the whole stdlib. `extern crate std;` is now E0463 like rustc.
- `RsUnusedImportInspection`: `use <crate> as _` / `use ::<crate> as _` of a crate root is used.
- `tools/qa/repro.py`: `--at FILE:LINE:COL` probes (no edits of private code), `--quiescent`, `--settle`, `--status`; they combine
  with `--strict` (probe failures and missing `--expect`ed labels count as failures).

**Second attempt.** The first version also attached the workspace of files opened outside the workspace folders. In the shared
engine test session, `analyzes_cargo_manifests` opens a stray `Cargo.toml` next to the fixture; attaching it started a sync
that the next feature toggles queued behind, so `enables_default_features_and_resets_toggled_ones` and the two cfg-disabled-code
tests read stale project state (reproducible with `--test-threads=1 analyzes_cargo_manifests enables_default_features
reports_no_errors_in_cfg`). Discovery on open is now limited to the workspace folders, and the nested-workspace test opens a
package outside the folder and checks that it isn't loaded.

## Verification on the user's project (private copy, not in the repo)

Scripted LSP session (`repro.py`) on the repository root, then on `e5/m55-he` as the root:

| | before | after |
|---|---|---|
| projects loaded from the root | 1 (failed, reported as `ok`, 0 files) | 4, firmware usable after 3.2 s, all after 7.4 s; the failing root reported with its cause |
| `he-daemon/src/main.rs` diagnostics | none (file in no crate) | 0, like `cargo check` (thumbv8m) |
| completion / hover / goto `hal::init`, `Se::new`, `se.process_toc_entry` | empty | correct items, signature + docs, `hal/src/*.rs` |
| `#[embassy_executor::main]` | — | resolves to `main_cortex_m` (the `platform-cortex-m` feature) |
| `hal/src/{lib,gpio,uart,se,i2c,spi,pinmux,time_driver}.rs` | none | no errors or warnings; weak warnings / hints only (unsafe call hints, impl member order, elidable lifetimes) |
| PAC items (`pac::CLKCTL_PER_SLV`, `crate::pac::LPGPIO`), `cortex_m::interrupt::InterruptNumber`, `crate::interrupt` (macro-generated module) | — | hover and goto into `pac/src/lib.rs` / the registry |
| `he-daemon/build.rs` (`std::env::var_os`) | — | resolves into std (build scripts keep the stdlib) |
| `e5/m55-he` opened directly | worked, but `use panic_halt as _` was a false "unused import" | 1 project `m55-he (thumbv8m.main-none-eabihf, 3 members)`, 0 diagnostics |
| rust-analyzer, root opened | — | no diagnostics published, no completion / hover / goto in the nested workspace |

Root workspace files, on a private copy with the one invalid manifest fixed: `drivers/bma400`, `crates/pipeline`, `crates/profile` have
no diagnostics; `crates/alif-proto` reports `Unresolved reference: String`, the same error `cargo check` reports (E0425).

Rerun of the second attempt (release build, same session; `repro.py --quiescent --status --at …`): from the repository root,
4 projects (root failed with its cause, `a32`, `m55-he` and `mcu` for thumbv8m) quiescent after 9.7 s; `he-daemon/src/main.rs`
and `hal/src/{lib,gpio,se,uart,time_driver}.rs` have no errors or warnings, `he-daemon/build.rs` none either; completion, hover and
goto work on HAL functions, methods and types, on PAC peripherals and modules, on `cortex_m` and `core` items and on
`#[embassy_executor::main]`; the `mcu` firmware sources and `e5/a32` have no errors. `cargo check` in `e5/m55-he` and `mcu`
(thumbv8m) is clean too. With `e5/m55-he` as the folder: 1 project, quiescent after 1.7 s, same results.

Synthetic regression tests (no user code): `rover-lsp/testdata/nested_embedded` (a root workspace, a nested firmware workspace
with `build.target = "thumbv8m.main-none-eabihf"`, target rustflags with `--cfg` and `-C target-cpu`, `[env]`, three no_std crates;
a broken nested workspace; a workspace too deep for the up-front search) driven by `tests::nested_workspaces` through the real
engine (the repository as the folder, with a package outside it that must not load, and the firmware workspace as the folder), plus unit tests of the discovery, the rustflags/cfg, the bare-metal stdlib dependencies, Cargo's error causes, and
`unused_import_tests` in rover-tests. serde (`test_suite/no_std`) and ripgrep (`fuzz`) now also load their nested workspaces
(+3 s each until quiescent).

## Known limitations

- Packages shared by workspaces with different targets (the stdlib, or crates.io crates used by host and firmware workspaces)
  are one crate per root module file, as in intellij-rust, so they get the cfgs of the first project that loads them (the
  folder's own project first). Package-local cfgs from build scripts are per package and unaffected.
- The 7.4 MB generated PAC file takes 83 s to get its first diagnostics, 11,606 "Unnecessary cast" weak warnings, although its
  manifest allows all clippy lints (`[lints.clippy]` isn't read yet).
- Host crates with `#![cfg_attr(not(test), no_std)]` get a false `Unresolved reference: std` in their `#[cfg(test)]` modules
  (one root-workspace crate here). `cfg(test)` is unknown for workspace crates, so the `cfg_attr` applies `no_std` while the test
  module stays enabled. Pre-existing and unrelated to the target config; fix in `stdlib_attributes`
  (`rover-core/src/resolve/name_resolution.rs`) and `file_stdlib_attributes` (`resolve2/facade_build_def_map.rs`) by honouring
  `no_std` only when its `cfg_attr` condition is true.
- Running Cargo in `mcu/` lets rustup install the components of its `rust-toolchain.toml`; this happens with Cargo itself too.
