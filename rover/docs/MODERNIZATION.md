# Rover Modernization Plan: Closing the Gap from intellij-rust (2023) to RustRover (2026)

## 1. Baseline & Scope

Rover starts by porting **`intellij-rust`** (archived 2024-01-12 at commit `c6657c02b`, functional freeze Nov 2023) into the 11-crate workspace defined in `rover/docs/ARCHITECTURE.md`. Inspection of `~/src/intellij-rust` shows the exact baseline Rover inherits from the initial port:

- **Rust language & edition ceiling**: `CargoWorkspace.Edition` ends at `EDITION_2021`; `compiler-features.json` stops at Rust `1.71.0` (`c_str_literals`, `async_fn_in_trait`, `return_position_impl_trait_in_trait`, `inline_const`, `raw_ref_op`, `let_chains`, `associated_type_bounds`, `trait_upcasting`, `lint_reasons`, `generic_arg_infer` are all still marked unstable `state: "active"`; `precise_capturing`, `unsafe_extern_blocks`, `unsafe_attributes`, `gen_blocks`, `offset_of`, `cfg_select`, `cfg_boolean_literals`, `min_exhaustive_patterns`, `const_refs_to_static`, `diagnostic_namespace` are missing or incomplete).
- **Proc-macro server ABI ceiling**: `ProMacroExpanderVersion` only implements protocol versions `0`, `1`, and `2` (`ENCODE_CLOSE_SPAN_VERSION`), which fails against `rust-analyzer-proc-macro-srv` in Rust `1.78+` (API v3–v6+).
- **Outdated defaults in `intellij-rust`**:
  - `CargoWorkspace` enables **all** Cargo features by default (`FeatureState.Enabled`), causing conflicting-feature false positives.
  - `org.rust.macros.proc`, `org.rust.mir.move-analysis`, `org.rust.mir.borrow-check`, and `org.rust.ide.intentions.macros.function-like` are all `percentOfUsers="0"` in `src/main/resources-stable/META-INF/experiments.xml` (while `org.rust.cargo.evaluate.build.scripts` is already `100%`).
  - `RustfmtProjectSettingsService.useRustfmt` and `RsExternalLinterProjectSettingsService.runOnTheFly` both default to `false`.
- **MIR gap**: `MirBuilder.kt:2077` leaves `is ThirExpr.ConstBlock -> TODO()`.
- **Zed UI baseline**: Baseline `intellij-rust` UI surfaces (Cargo Workspace & Features Panel in `cargo_panel.rs`, External Linter status bar widget in `linter_status.rs`, Macro Expansion modal in `macro_expansion.rs`, notification banners, and refactoring modals) are designed in `rover/docs/ZED_INTEGRATION.md` (`crates/rover_ui`). Items marked `UI: Yes` (`needs_ui: true`) below require new or extended surfaces in `crates/rover_ui` beyond that baseline.

This document inventories every material Rust code-intelligence improvement shipped in **RustRover 2023.3 through 2026.3.2** (latest release as of late 2026), together with Rust `1.72`–`1.99` / **Edition 2024** language changes and high-impact long-standing `intellij-rust` bugs worth fixing during or immediately after the port. The machine-readable backlog lives in `rover/plan/modernization.json` (**69 items**: `R-001`–`R-069`).

### Sources & Exclusions

- **Public sources only**: JetBrains RustRover "What's New" pages (`jetbrains.com/rust/whatsnew/*`), RustRover blog (`blog.jetbrains.com/rust/*`), RustRover documentation (`jetbrains.com/help/rust/*`), public JetBrains YouTrack `RUST` release notes (`RUST-A-5` / `RUST-A-18` through `RUST-A-448`) and public `RUST-*` issues, `intellij-rust` GitHub issues, and official Rust release notes. No proprietary code was inspected or reverse-engineered.
- **Intentionally excluded**: Proprietary AI/LLM features (Mellum, Junie, JetBrains Air, Full-Line ML completion, Fix/Explain with AI, Debugger MCP), native LLDB/GDB debugger UI & profiling UI (handled separately by Zed's debugger), JetBrains Gateway/licensing/VCS/terminal emulator changes, and blockchain-specific plugins (Solana/Anchor).

---

## 2. Inventory Summary

| Area | Total | P0 | P1 | P2 | Needs Zed UI | Primary Crate(s) |
|---|---:|---:|---:|---:|---:|---|
| [1. Language Support (Rust 1.72–1.99 & Edition 2024)](#area-1-language-support) | 14 | 12 | 2 | 0 | 0 | `rover-base`, `rover-cargo`, `rover-syntax`, `rover-core` |
| [2. Type Inference & Name Resolution](#area-2-type-inference-and-name-resolution) | 7 | 1 | 6 | 0 | 1 | `rover-core` |
| [3. Borrow Checker & MIR](#area-3-borrow-checker-and-mir) | 4 | 1 | 2 | 1 | 2 | `rover-core`, `rover-ide` |
| [4. Macro Expansion](#area-4-macro-expansion) | 7 | 4 | 2 | 1 | 1 | `rover-core`, `rover-db`, `rover-ide` |
| [5. Inspections, Quick-Fixes, Intentions & Hints](#area-5-inspections-quick-fixes-intentions-and-hints) | 7 | 1 | 4 | 2 | 1 | `rover-ide`, `rover-lsp` |
| [6. Completion (Non-ML)](#area-6-completion) | 4 | 0 | 4 | 0 | 1 | `rover-ide` |
| [7. Navigation, Refactorings & Ecosystem](#area-7-navigation-refactorings-and-ecosystem) | 6 | 2 | 2 | 2 | 3 | `rover-ide` |
| [8. Cargo, Cargo.toml, Toolchains, Rustfmt & Linters](#area-8-cargo-toolchains-rustfmt-and-external-linters) | 6 | 5 | 1 | 0 | 2 | `rover-cargo`, `rover-toml`, `rover-ide` |
| [9. Test Runner, Benchmarks & Runnables](#area-9-test-runner-benchmarks-and-runnables) | 4 | 2 | 1 | 1 | 3 | `rover-ide` |
| [10. Documentation Rendering & Rustdoc](#area-10-documentation-rendering-and-rustdoc) | 1 | 0 | 1 | 0 | 0 | `rover-ide` |
| [11. Performance & Concurrency](#area-11-performance-and-concurrency) | 5 | 5 | 0 | 0 | 0 | `rover-db`, `rover-core`, `rover-ide` |
| [12. Well-Known intellij-rust Bugs & Gaps](#area-12-well-known-intellij-rust-bugs-and-gaps) | 4 | 2 | 2 | 0 | 0 | `rover-core`, `rover-ide` |
| **Total** | **69** | **35** | **27** | **7** | **14** | **8 Rover crates (+ `crates/rover_ui` for UI items)** |

By size: **16 S**, **43 M**, **10 L**.
By primary crate: `rover-ide` (31), `rover-core` (23), `rover-syntax` (5), `rover-cargo` (4), `rover-db` (2), `rover-toml` (2), `rover-base` (1), `rover-lsp` (1).

---

## Area 1: Language Support

Every Rust user on modern toolchains (1.75–1.99, Edition 2024) hits immediate parse errors or false-positive `E0658`/`E0133`/`E0308`/`E0706` diagnostics without these items.

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-001` | Sync `compiler-features.json` and `builtin-attributes.json` through Rust 1.99+ | P0 | S | `rover-base` | `CompilerFeature`, `compiler-info/*.json` | No | RustRover 2023.3–2026.3 (`RUST-13798`, `RUST-14007`, `RUST-13303`, `RUST-13667`, `RUST-17700`) |
| `R-002` | Rust Edition 2024 core model, prelude, `resolver = "3"`, and edition diagnostics | P0 | M | `rover-cargo` | `CargoWorkspace.Edition`, `resolve2`, `toml` | No | RustRover 2024.3–2025.2 (`RUST-14723`, `RUST-16908`, `RUST-14610`, `RUST-14714`, `RUST-17189`, `RUST-17192`) |
| `R-003` | `unsafe extern` blocks and `safe`/`unsafe` foreign items | P0 | M | `rover-syntax` | `RustParser.bnf`, `RsErrorAnnotator`, `RsUnsafeExpressionInspection` | No | RustRover 2024.3–2026.3 (`RUST-14586`, `RUST-16099`, `RUST-17190`, `RUST-19194`, `RUST-21168`) |
| `R-004` | `#[unsafe(...)]` attributes (`unsafe_attributes`) | P0 | S | `rover-syntax` | `RustParser.bnf`, `RsMetaItem`, `RsAttrAnnotator` | No | Edition 2024 / Rust 1.82 (`RUST-17191`, `RUST-14723`) |
| `R-005` | RPITIT (`impl Trait` in traits) and AFIT (`async fn` in traits) | P0 | L | `rover-core` | `RsErrorAnnotator`, `RsTypeInferenceWalker`, `ImplementMembersFix` | No | Rust 1.75 (`RUST-13141`, `RUST-10630`, `RUST-17427`) |
| `R-006` | Precise capturing (`use<...>`) and Edition 2024 RPIT lifetime capture rules | P0 | M | `rover-syntax` | `RustParser.bnf`, `stubs`, `resolve`, `TyAnon` | No | Rust 1.82 / 1.87 (`RUST-14755`, `RUST-16036`, `RUST-16079`) |
| `R-007` | Async closures (`async \|\| {}`) and `AsyncFn` / `AsyncFnMut` / `AsyncFnOnce` traits | P0 | L | `rover-core` | `RsTypeInferenceWalker`, `ImplLookup`, `MirBorrowCheck` | No | Rust 1.85 / RustRover 2025.2 (`RUST-13992`, `RUST-16902`, `RUST-17732`, `RUST-18184`, `RUST-18759`, `RUST-19184`) |
| `R-008` | `let` chains stabilization, type inference, and MIR borrow-checker support | P0 | M | `rover-core` | `CompilerFeature`, `MirBuilder`, `MirBorrowCheck` | No | Rust 1.88 / RustRover 2025.2 (`RUST-17700`, `RUST-18118`, `RUST-18401`) |
| `R-009` | Trait object upcasting coercion (`trait_upcasting`) | P0 | M | `rover-core` | `TypeCoercion`, `ImplLookup` | No | Rust 1.86 (`rust-lang/rust#65991`) |
| `R-010` | Inline `const { ... }` expressions (MIR + const-eval) and inline const patterns | P0 | M | `rover-core` | `RustParser.bnf`, `MirBuilder`, `ConstValue`, `checkMatch` | No | Rust 1.79 (`RUST-7028`) |
| `R-011` | Raw borrow operators (`&raw const`/`&raw mut`), `const_refs_to_static`, `const_mut_refs`, and `generic_arg_infer` | P0 | S | `rover-core` | `RsErrorAnnotator`, `RsTypeInferenceWalker` | No | Rust 1.82–1.89 (`RUST-17326`, `RUST-14335`, `RUST-18067`) |
| `R-012` | `gen` / `async gen` blocks, `gen fn`, and Edition 2024 `gen` keyword | P1 | M | `rover-syntax` | `RustLexer.flex`, `RustParser.bnf`, `RsEditionKeywordsAnnotator` | No | RustRover 2024.1–2024.3 (`RUST-12991`, `RUST-13334`, `RUST-13354`, `RUST-14264`, `RUST-16762`) |
| `R-013` | `#[expect(...)]` lint suppression and `#[diagnostic::on_unimplemented]` | P0 | S | `rover-core` | `RsLintLevel`, `RsAttrAnnotator`, `RsDeprecatedInspection` | No | Rust 1.78 / 1.81 (`RUST-17143`, `RUST-20190`, `RUST-13798`) |
| `R-014` | Post-1.79 syntax & exhaustiveness updates (`cfg(true/false)`, `associated_type_bounds`, `min_exhaustive_patterns`, `c_variadic`, `super let`, `postfix_match`, `[const]`, `final`) | P1 | M | `rover-syntax` | `RustParser.bnf`, `CfgEvaluator`, `checkMatch` | No | RustRover 2024.2–2026.3 (`RUST-16009`, `RUST-13969`, `RUST-17328`, `RUST-15403`, `RUST-20781`, `RUST-17539`, `RUST-13965`, `RUST-19789`, `RUST-20443`, `RUST-17267`, `RUST-18980`) |

### Key Behavioral Details
- **Edition 2024 semantics (`R-002`–`R-004`, `R-006`, `R-012`)**: Must strictly gate breaking rules on `Edition::Edition2024` so Edition 2021 crates do not get false `E0133` on `std::env::set_var` (`RUST-14610`), bare `extern "C"`, bare `#[no_mangle]`, or `let gen = 1;`.
- **Standard library parse cleanliness (`R-014`)**: Rust 1.85–1.99's `core`/`alloc`/`std` uses `for<'a> [const] Trait`, `super let`, `final fn`, `#[attr]` on `where` predicates, `#![attr]` inside `{ ... }`, and `cfg(true)`/`cfg(false)`. Supporting these prevents cascading syntax/stub failures when indexing modern toolchains.

---

## Area 2: Type Inference and Name Resolution

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-015` | Move trait & inherent `impl` lookup from `RsImplIndex` stub index into `CrateDefMap` | P0 | L | `rover-core` | `resolve2.CrateDefMap`, `resolve.ImplLookup`, `RsImplIndex` | No | RustRover 2024.3–2025.1 (`RUST-15811`, `RUST-16899`) |
| `R-016` | Expanded `E0277` trait-bound diagnostics and std derive field checks | P1 | M | `rover-core` | `RsTypeCheckInspection`, `ObligationForest`, `RsFormatMacroAnnotator` | No | RustRover 2024.1–2024.2 (`RUST-13383`, `RUST-13447`, `RUST-13496`–`13499`, `RUST-11316`, `RUST-13754`, `RUST-15502`) |
| `R-017` | Expanded `E0308`/`E0599` diagnostics and structured compound type-mismatch diff | P1 | M | `rover-core` | `RsTypeInferenceWalker`, `RsDiagnostic`, `presentation` | Yes | RustRover 2024.2 / 2025.2 (`RUST-17099`, `RUST-13054`, `RUST-14672`, `RUST-15023`, `RUST-5656`) |
| `R-018` | `cfg`-disabled symbol & macro resolution, `cfg` on generic params, and stdlib `cfg(feature)` | P1 | M | `rover-core` | `CrateDefMap`, `RsResolve`, `checkMatch` | No | RustRover 2024.1–2026.2 (`RUST-11907`, `RUST-12741`, `RUST-17855`, `RUST-17531`, `RUST-17131`, `RUST-17408`, `RUST-20251`) |
| `R-019` | Resolve `extern type`, `rustc_*` compiler crates, `imported_main`, and fully-qualified primitives | P1 | S | `rover-core` | `CrateGraphService`, `CrateDefMap`, `RsResolve` | No | RustRover 2024.1–2026.1 (`RUST-11921`, `RUST-4908`, `RUST-13964`, `RUST-14038`) |
| `R-020` | Fix `E0603` private import detection, multi-resolve associated types, and unstable stdlib method shadowing | P1 | M | `rover-core` | `RsResolve`, `MethodResolve`, `RsVisibilityAnnotator` | No | RustRover 2024.3–2026.2 (`RUST-8500`, `RUST-16198`, `RUST-14616`, `RUST-13860`, `RUST-14508`, `RUST-16446`, `RUST-19928`, `RUST-12402`) |
| `R-021` | Fix `E0070` invalid assignment LHS and `Deref` supertrait field/method lookup | P1 | S | `rover-core` | `RsErrorAnnotator`, `AutoDeref` | No | RustRover 2024.3–2025.3 (`RUST-15031`, `RUST-15794`, `RUST-16270`, `RUST-18281`) |

### Key Architectural Shift (`R-015`)
In `intellij-rust`, `ImplLookup` queries a project-wide `RsImplIndex` stub index and then filters impls post-hoc, which leaks impls across unrelated workspace crates, struggles with macro-expanded impls, and ignores per-crate feature sets. RustRover moved impl collection into `CrateDefMap` (`RUST-15811`), matching rust-analyzer's per-crate `InherentImpls`/`TraitImpls` design. Adopting this during or right after Phase 2 fixes an entire family of cross-crate resolution and macro-impl bugs.

---

## Area 3: Borrow Checker and MIR

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-022` | Enable MIR move analysis and borrow checker by default with destructuring assignment | P0 | L | `rover-core` | `lang.core.mir.*`, `RsExperiments` | No | RustRover 2024.1–2025.2 (`RUST-11926`, `RUST-11373`, `RUST-15262`, `RUST-13728`, `RUST-13729`, `RUST-15194`, `RUST-18018`, `RUST-15065`, `RUST-15305`) |
| `R-023` | Multispot borrow-checker diagnostics, `Explain E0382`, and `Navigate to Cause` | P1 | M | `rover-ide` | `MirBorrowCheck`, `RsExternalLinterPass`, `RsDiagnostic` | Yes | RustRover 2024.1–2024.3 (`RUST-13959`, `RUST-14058`, `RUST-15294`, `RUST-15745`, `RUST-15986`, `RUST-16295`–`16297`, `RUST-21403`) |
| `R-024` | Variable lifetime visualization for borrow-checker errors | P2 | M | `rover-ide` | `MirBorrowCheck`, `RsExternalLinterPass` | Yes | RustRover 2024.3 (`RUST-15815`, `RUST-16303`) |
| `R-025` | Inlay hints for implicit mutable borrows and reborrows | P1 | M | `rover-ide` | `ide.hints`, `RsTypeInferenceWalker` | No | RustRover 2025.2 (`RUST-17714`) |

---

## Area 4: Macro Expansion

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-026` | Upgrade `ProcMacroServerPool` to proc-macro-srv API versions 3–6+ and pass `OUT_DIR` | P0 | L | `rover-core` | `lang.core.macros.proc.*` | No | RustRover 2024.1–2025.1 (`RUST-12976`, `RUST-15059`, `RUST-13238`, `RUST-15295`) |
| `R-027` | Enable all proc macros by default, expand optional workspace deps, and pre-strip `cfg`/`cfg_attr` for derives | P0 | M | `rover-core` | `RsExperiments`, `CargoBuildScripts`, `ProcMacroExpander` | No | RustRover 2024.2 (`RUST-13176`, `RUST-13318`, `RUST-12704`, `RUST-9732`) |
| `R-028` | Builtin `offset_of!`, `cfg_select!`, and stdlib `cfg!` macro expansion | P0 | M | `rover-core` | `lang.core.macros.builtin.*` | No | RustRover 2024.2–2026.1 (`RUST-13941`, `RUST-14648`, `RUST-21486`, `RUST-18215`, `RUST-18781`, `RUST-18898`) |
| `R-029` | Declarative macro 2024 `expr`/`expr_2021` specifiers, `macro_metavar_expr` (`${count}`, `$$`), and `${concat}` | P0 | M | `rover-core` | `lang.core.macros.decl.*`, `RustParser.bnf` | No | RustRover 2024.3–2025.2 (`RUST-16008`, `RUST-15817`, `RUST-14647`) |
| `R-030` | Full-text indexing of macro expansions, clean expansion output, and one-step macro preview | P1 | M | `rover-db` | `MacroExpansionOverlay`, `RsShowMacroExpansionGroup` | No | RustRover 2025.1 / 2026.1 (`RUST-16580`, `RUST-15116`) |
| `R-031` | Intentions, quick-fixes, lints, and highlighting inside function-like and attribute proc-macro calls | P1 | M | `rover-ide` | `ide.intentions`, `ide.fixes`, `RsSyntaxHighlighter` | No | RustRover 2024.2 (`RUST-14850`, `RUST-10950`, `RUST-13009`, `RUST-13021`, `RUST-10945`, `RUST-14054`, `RUST-10942`) |
| `R-032` | Interactive declarative macro (`macro_rules!`) tester | P2 | M | `rover-ide` | `lang.core.macros.decl.MacroExpander` | Yes | RustRover 2026.2 (`RUST-19833`) |

### Critical Blocker Note (`R-026`)
`intellij-rust`'s `ProMacroExpanderVersion` stops at v2. Every Rust toolchain from `1.78` onward ships `rust-analyzer-proc-macro-srv` speaking API v3–v6+ (global spans, `SpanData` tables, extended leaf data). `R-026` is mandatory for proc macros to function on any current Rust toolchain.

---

## Area 5: Inspections, Quick-Fixes, Intentions, and Hints

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-033` | Convert error annotators into configurable inspections | P1 | M | `rover-ide` | `ide.annotator.RsErrorAnnotator`, `ide.inspections` | No | RustRover 2024.1–2024.3 (`RUST-13854`–`RUST-15024`) |
| `R-034` | New inspections: `Unnecessary return`, `unwrap()` to `?`, condition always true/false, duplicated `macro_rules!` branch, circular `#[path]`, `proc-macro` exports | P1 | M | `rover-ide` | `ide.inspections.*` | No | RustRover 2024.1–2024.3 (`RUST-14969`, `RUST-15599`, `RUST-16028`, `RUST-10426`, `RUST-11397`, `RUST-14426`, `RUST-9479`, `RUST-9665`) |
| `R-035` | New quick-fixes and intentions for everyday Rust idioms | P1 | M | `rover-ide` | `ide.fixes.*`, `ide.intentions.*` | No | RustRover 2024.1–2026.2 (`RUST-13779`, `RUST-11210`, `RUST-11601`, `RUST-12605`, `RUST-13076`, `RUST-12084`, `RUST-14592`, `RUST-11966`, `RUST-16025`, `RUST-18391`, `RUST-12300`) |
| `R-036` | Color-coded inline error descriptions at caret with typing debounce | P2 | S | `rover-lsp` | `ide.highlight` | Yes | RustRover 2025.1 (`RUST-16395`, `RUST-16667`, `RUST-16668`, `RUST-16586`) |
| `R-037` | Inlay hints for `async` method chains and `?` operator chains | P1 | S | `rover-ide` | `ide.hints.type.RsChainMethodTypeHintsProvider` | No | RustRover 2024.2 (`RUST-15181`, `RUST-15182`, `RUST-11585`) |
| `R-038` | Target loop highlighting on `continue`/`break` and overloaded-operator semantic tokens | P2 | S | `rover-ide` | `ide.highlight.*`, `RsColors` | No | RustRover 2025.2 (`RUST-17987`, `RUST-17720`) |
| `R-039` | Format-macro (`format!`/`println!`/`panic!`/`column!`) argument resolution, rename, and unused warnings | P0 | M | `rover-ide` | `format_parser`, `RsFormatMacroAnnotator`, `RsLivenessAnalysis` | No | RustRover 2024.1–2024.3 (`RUST-12032`, `RUST-13110`, `RUST-15516`, `RUST-14253`, `RUST-9853`, `RUST-13714`) |

---

## Area 6: Completion

(Full-line deep learning and cloud AI completion are excluded per scope.)

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-040` | Highlight moved local variables (`E0382`) in completion suggestions | P1 | S | `rover-ide` | `lang.core.completion`, `MirBorrowCheck` | Yes | RustRover 2025.1 (`RUST-15293`) |
| `R-041` | `?` operator completion, local variables in struct literals with `Create field`, and unresolved-reference item name completion | P1 | M | `rover-ide` | `lang.core.completion.*` | No | RustRover 2024.2 / 2026.2 (`RUST-18765`, `RUST-14780`) |
| `R-042` | Implicit `self.`/`Self::` completion, `cfg`-disabled completion, ABI names, and substituted generic type presentation | P1 | M | `rover-ide` | `lang.core.completion.*` | No | RustRover 2024.1–2024.2 (`RUST-12932`, `RUST-12139`, `RUST-7738`, `RUST-11507`, `RUST-12623`, `RUST-13210`) |
| `R-043` | Fix noisy completion regressions (`extern crate core`, `into_string` on `&str`, `unwrap` chains, renamed packages) | P1 | S | `rover-ide` | `lang.core.completion.*`, `RsImportHelper` | No | RustRover 2024.1–2025.2 (`RUST-15692`, `RUST-14879`, `RUST-14847`, `RUST-12835`, `RUST-13143`, `RUST-13676`) |

---

## Area 7: Navigation, Refactorings, and Ecosystem

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-044` | Rust-aware Call Hierarchy (incoming & outgoing calls, trait vs concrete impls) | P0 | L | `rover-ide` | New `rover-ide::hierarchy` + `rover-lsp` | No | RustRover 2026.1 (`RUST-7323`) |
| `R-045` | Smarter `Optimize Imports` (external linter integration, macro-aware, rustfmt-aware, conservative large-file mode) | P0 | M | `rover-ide` | `ide.refactoring.RsImportOptimizer` | No | RustRover 2024.2–2026.2 (`RUST-15140`, `RUST-12960`, `RUST-18774`, `RUST-15977`, `RUST-20744`, `RUST-13504`, `RUST-12349`) |
| `R-046` | `Rename Cargo Package` refactoring and `Copy Qualified Rust Path` (`a::b::c`) | P1 | M | `rover-ide` | `ide.refactoring`, `toml` | Yes | RustRover 2025.2 / 2026.2 (`RUST-18150`, `RUST-20094`) |
| `R-047` | Simplified `New Rust Module` creation with configurable visibility and auto-attachment | P1 | S | `rover-ide` | `ide.actions.RsCreateFileAction` | Yes | RustRover 2025.2 / 2026.1 (`RUST-12697`, `RUST-14404`, `RUST-16051`) |
| `R-048` | Automatic SQLx language injection and `.env` file cross-references | P2 | M | `rover-ide` | `ide.injected`, `completion`, `resolve` | No | RustRover 2025.1 / 2026.2 (`RUST-11599`, `RUST-18167`, `RUST-18706`) |
| `R-049` | Web backend route discovery, navigation, and inlays for `axum` and `reqwest` | P2 | L | `rover-ide` | New `rover-ide::endpoints` + `rover-lsp` | Yes | RustRover 2026.2 (`RUST-20142`–`20145`, `RUST-20404`) |

---

## Area 8: Cargo, Toolchains, Rustfmt, and External Linters

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-050` | Enable only default Cargo features by default, non-cumulative features, Cargo features UI reset, and auto-sync on `Cargo.toml` edit | P0 | M | `rover-cargo` | `CargoWorkspace`, `FeatureGraph`, `CargoProjectsService` | Yes | RustRover 2024.3 / 2025.1 (`RUST-15572`, `RUST-16775`, `RUST-15495`, `RUST-12629`, `RUST-13448`, `RUST-9833`) |
| `R-051` | `Cargo.toml` JSON-schema completion/validation and Workspace Inheritance support | P0 | M | `rover-toml` | `org.rust.toml.*` | No | RustRover 2024.2–2025.2 (`RUST-13389`, `RUST-13687`, `RUST-13979`, `RUST-9425`, `RUST-13273`, `RUST-14361`, `RUST-17534`, `RUST-20988`) |
| `R-052` | `Cargo.toml` Unused Dependencies inspection and removal quick-fix | P1 | M | `rover-toml` | `org.rust.toml.inspections` | No | RustRover 2024.3 (`RUST-15557`, `RUST-16402`, `RUST-16437`, `RUST-16344`, `RUST-16240`, `RUST-16354`) |
| `R-053` | Modern toolchain discovery: `rustup` 1.28+, `rust-toolchain.toml`, read-only/Nix stdlib, `build-std`, and Ferrocene | P0 | M | `rover-cargo` | `cargo.toolchain.*`, `StandardLibrary` | No | RustRover 2025.1–2026.2 (`RUST-17221`, `RUST-17235`, `RUST-12538`, `RUST-7912`, `RUST-11946`, `RUST-16842`, `RUST-19392`, `RUST-14468`, `RUST-14470`) |
| `R-054` | Enable `rustfmt` by default, respect `#[rustfmt::skip]`, and support non-`rustup` `rustfmt` | P0 | S | `rover-ide` | `RustfmtProjectSettingsService`, `Rustfmt`, `formatter` | No | RustRover 2024.3 (`RUST-6121`, `RUST-13604`, `RUST-14326`, `RUST-14013`, `RUST-15150`, `RUST-19500`) |
| `R-055` | External linter (`cargo check`/`clippy`) on-the-fly by default, deduplication, and multi-step compiler fixes | P0 | L | `rover-cargo` | `RsExternalLinterProjectSettingsService`, `RsExternalLinterPass`, `RustcMessage` | Yes | RustRover 2024.3 / 2025.1 (`RUST-16120`, `RUST-15354`, `RUST-15352`, `RUST-15525`, `RUST-13055`, `RUST-17389`, `RUST-19893`, `RUST-15285`, `RUST-16352`, `RUST-20589`) |

---

## Area 9: Test Runner, Benchmarks, and Runnables

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-056` | Native `cargo-nextest` test runner integration | P0 | M | `rover-ide` | `cargo.runconfig.test.*` | Yes | RustRover 2026.1 (`RUST-12459`, `RUST-19506`–`19508`, `RUST-19798`) |
| `R-057` | Criterion.rs benchmark runnables and `harness = false` target handling | P1 | S | `rover-ide` | `cargo.runconfig.test`, `CargoWorkspace` | No | RustRover 2026.2 (`RUST-12355`, `RUST-20298`, `RUST-20299`, `RUST-7891`) |
| `R-058` | Cargo `--profile` selector, no double-compilation on tests, and `rstest`/`test_case`/doctest fixes | P0 | M | `rover-ide` | `cargo.runconfig.*`, `ide.search` | Yes | RustRover 2024.2–2026.1 (`RUST-12732`, `RUST-15597`, `RUST-15566`, `RUST-13368`, `RUST-17453`, `RUST-19638`, `RUST-13399`, `RUST-8040`, `RUST-16484`, `RUST-17515`, `RUST-4436`, 2025.3 profile menu) |
| `R-059` | Terminal `cargo test` target completion and clickable subcrate compiler paths | P2 | S | `rover-ide` | `cargo.runconfig.filters`, CLI completion | Yes | RustRover 2024.3 (`RUST-15753`, `RUST-11550`, `RUST-15424`, `RUST-9487`) |

---

## Area 10: Documentation Rendering and Rustdoc

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-060` | Quick Documentation macro expansion preview, intra-doc link fixes, and doctest return type inference | P1 | M | `rover-ide` | `ide.docs.*`, `lang.doc.*`, `ide.injected` | No | RustRover Docs & 2024–2026 fixes (`RUST-17614`, `RUST-10099`, `RUST-13152`, `RUST-14700`, `RUST-20212`) |

---

## Area 11: Performance and Concurrency

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-061` | Avoid double type inference in file copy during completion | P0 | M | `rover-ide` | `lang.core.completion.Utils`, `RsCompletionContext` | No | RustRover 2025.2 (`RUST-18040`, `RUST-18325`) |
| `R-062` | Preserve local macro expansions and optimize incremental local-item & function-body analysis | P0 | L | `rover-db` | `StructureChangeClassifier`, `MacroExpansionSharedCache`, `RsLocalDefMap` | No | RustRover 2025.2–2026.3 (`RUST-18350`, `RUST-18359`, `RUST-21620`, `RUST-14155`, `RUST-21429`) |
| `R-063` | Scope Find Usages to reverse dependencies (`rdeps`) and optimize trait-member & `self` search | P0 | M | `rover-ide` | `CrateGraphService`, `RsFindUsagesHandler` | No | RustRover 2026.1–2026.3 (`RUST-19894`, `RUST-18963`, `RUST-21041`) |
| `R-064` | Skip macro expansion in dependency tests, compact `CrateDefMap` memory, and persistent stdlib/macro cache | P0 | M | `rover-core` | `DefCollector`, `CrateDefMap`, `MacroExpansionSharedCache` | No | RustRover 2024.3–2026.3 (`RUST-14270`, `RUST-21201`, `RUST-13228`, `RUST-15333`, `RUST-15336`, `RUST-12851`) |
| `R-065` | Eliminate exponential hangs and lock deadlocks (const-generic impl filtering, nested `vec![]` MIR, `DefMap` cancellation, regex/quote freezes) | P0 | M | `rover-core` | `ImplLookup`, `MirBuilder`, `DefMapService`, `RsFormatter`, `RustLexer` | No | RustRover 2024.1–2026.3 (`RUST-11763`, `RUST-19302`, `RUST-20908`, `RUST-15508`, `RUST-19643`, `RUST-21325`, `RUST-10298`) |

---

## Area 12: Well-Known intellij-rust Bugs and Gaps

These recurring defects were open when `intellij-rust` was archived (or persisted into early RustRover) and disproportionately hurt user trust in editor diagnostics. Fixing them proactively during or immediately after the port pays off across every Rust codebase.

| ID | Title | Prio | Size | Crate | intellij-rust Subsystem | UI | Origin / Sources |
|---|---|---:|---:|---|---|---:|---|
| `R-066` | Fix high-impact false positives (`Collection::join`, `Arc<Mutex<T>>: Debug`, `u8` exhaustive match, `tokio::select!`, `nalgebra` `Copy`, `Box<dyn Fn + Send>`) | P0 | M | `rover-core` | `ImplLookup`, `checkMatch`, `MirBorrowCheck`, `RsTypeInferenceWalker` | No | `intellij-rust#5318`, `RUST-19863`, `RUST-20770`, `RUST-4311`, `RUST-12871`, `RUST-11677`, `RUST-13762`, `RUST-17302`, `RUST-18212` |
| `R-067` | Fix macro resolution & caching bugs (multi-use `include!`, `enum_dispatch`/`napi`/Anchor attr macros, external-file invalidation, `Span::local_file`) | P0 | L | `rover-core` | `DefCollector`, `MacroExpansionManager`, `ProcMacroServerPool`, `BuiltinMacroExpander` | No | `RUST-12626`, `RUST-11565`, `RUST-8813`, `RUST-15662`, `RUST-15233`, `RUST-19201`, `RUST-13614`, `RUST-15762`, `RUST-18217`, `RUST-10332`, `RUST-19891`, `RUST-12814` |
| `R-068` | Fix false-positive unused-import, unused-binding, unreachable-pattern, and lint warnings | P1 | M | `rover-ide` | `RsUnusedImportInspection`, `RsLivenessAnalysis`, `RsUnreachablePatternInspection`, `RsWrongSelfConventionInspection` | No | `RUST-12956`, `RUST-17406`, `RUST-17717`, `RUST-13567`, `RUST-7742`, `RUST-16283`, `RUST-10112`, `RUST-7087`, `RUST-16128`, `RUST-20863`, `RUST-12587` |
| `R-069` | Fix `Implement Members` generic order, `rust_analyzer` attributes, raw-string whitespace, and `const` `assert!` suggestion | P1 | S | `rover-ide` | `ImplementMembersFix`, `RsAttrAnnotator`, `RsPasteHandler`, `RsAssertEqualInspection` | No | `RUST-17402`, `RUST-20491`, `RUST-10995`, `RUST-3649`, `RUST-10079` |

---

## 3. Recommended Phasing Order

1. **Wave 1 — Immediate Rust 2024 & Toolchain Viability (P0 Blockers)**:
   `R-001`, `R-002`, `R-003`, `R-004`, `R-026`, `R-027`, `R-028`, `R-029`, `R-050`, `R-051`, `R-053`, `R-054`, `R-055`.
   *Unblocks modern Rust toolchains (`1.78`–`1.99`, `rustup 1.28+`, Edition 2024, proc-macro-srv v3–v6+, default Cargo features, default rustfmt & external linter).*
2. **Wave 2 — Semantic Engine & Performance Core (P0 Semantics)**:
   `R-005`, `R-006`, `R-007`, `R-008`, `R-009`, `R-010`, `R-011`, `R-013`, `R-015`, `R-022`, `R-039`, `R-044`, `R-045`, `R-056`, `R-058`, `R-061`–`R-067`.
   *Delivers AFIT/RPITIT, async closures, trait upcasting, inline const MIR, `CrateDefMap` impl lookup, MIR borrowck by default, Call Hierarchy, `cargo-nextest`, major speedups, and fixes the worst `intellij-rust` false positives.*
3. **Wave 3 — Everyday IDE Polish (P1)**:
   `R-012`, `R-014`, `R-016`–`R-021`, `R-023`, `R-025`, `R-030`, `R-031`, `R-033`–`R-035`, `R-037`, `R-040`–`R-043`, `R-046`, `R-047`, `R-052`, `R-057`, `R-060`, `R-068`, `R-069`.
   *Completes inspections/quick-fixes, completion upgrades, unused dependency checks, Criterion benchmarks, implicit `&mut` hints, and rustdoc polish.*
4. **Wave 4 — Advanced Visual & Framework Features (P2)**:
   `R-024`, `R-032`, `R-036`, `R-038`, `R-048`, `R-049`, `R-059`.
   *Adds borrow-lifetime visualization, interactive `macro_rules!` tester, inline caret diagnostics, SQLx/`.env`, and `axum`/`reqwest` route navigation.*

---

## 4. Primary Public Reference Index

- RustRover What's New: `https://www.jetbrains.com/rust/whatsnew/2024-2/`, `.../2024-3/`, `.../2025-1/`, `.../2025-2/`, `.../2025-3/`, `.../2026-2/`, `.../2026-3/`, `https://www.jetbrains.com/rust/whatsnew/`
- RustRover Release Blogs:
  - 2026.3: `https://blog.jetbrains.com/rust/2026/11/05/new-in-rustrover-2026-3/`
  - 2026.2: `https://blog.jetbrains.com/rust/2026/07/22/whats-new-in-rustrover-2026-2/`
  - 2026.1 False Positives Campaign: `https://blog.jetbrains.com/rust/2026/06/09/fewer-false-positives-rustrover/`
  - 2026.1: `https://blog.jetbrains.com/rust/2026/03/30/whats-new-in-rustrover-2026-1/`
  - 2025.2: `https://blog.jetbrains.com/rust/2025/08/05/rustrover-2025-2-is-now-available/`
  - 2025.1: `https://blog.jetbrains.com/rust/2025/04/16/rustrover-2025-1-is-now-available/`
  - Q4 2023 / GA: `https://blog.jetbrains.com/rust/2024/02/14/rustrover-q4-2023-features/`, `https://blog.jetbrains.com/rust/2024/05/21/rustrover-is-released-and-includes-a-free-non-commercial-option/`
- RustRover Documentation: `https://www.jetbrains.com/help/rust/rust-cfg-support.html`, `https://www.jetbrains.com/help/rust/rust-cargo-tool-window.html`, `https://www.jetbrains.com/help/rust/rustfmt.html`, `https://www.jetbrains.com/help/rust/rust-external-linters.html`, `https://www.jetbrains.com/help/rust/viewing-reference-information.html`
- JetBrains YouTrack RustRover Release Notes & Issue Tracker: `https://youtrack.jetbrains.com/articles/RUST-A-5/Release-Notes`, `https://youtrack.jetbrains.com/issues/RUST`
- Archived `intellij-rust` Issue Tracker: `https://github.com/intellij-rust/intellij-rust/issues`
