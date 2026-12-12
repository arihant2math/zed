# Rover Cleanup Phase Audit & Plan

Audit of accumulated cruft across the `rover/` Cargo workspace (`1,922` `.rs` files, `496,421` LOC across 11 crates) and the Zed-side fork additions/modifications (`61` non-`rover/` files, `+25,983 / -399` LOC, including `crates/rover_ui` with `23` files / `22,578` LOC).

The goal of Phase 9 (`rover/plan/cleanup_tasks.json`, tasks `C01`–`C12`) is to make Rover read and build like a hand-maintained Rust codebase — zero compiler warnings, zero clippy warnings, `cargo fmt` clean, lean dependencies, consolidated helpers, no dead shims, manageable file sizes, minimal upstream Zed diff — **with zero behaviour change**.

---

## Executive Summary

| Category | Current Count | Primary Hotspots | Target Task(s) |
|---|---:|---|---|
| `cargo check --workspace --all-targets` warnings | **277** raw (**143** unique) | `rover-ide` (71), `rover-core` (64), `rover-tests` (6), `rover-toml` (2) | `C03`, `C05`, `C07`, `C09` |
| `cargo clippy --workspace --all-targets` warnings | **788** raw (**396** unique) | `rover-ide` (179), `rover-core` (174), `rover-tests` (19), `rover-base` (9), `rover-toml` (6), `rover-test-harness` (6), `rover-lsp` (2), `rover-db` (1) | `C01`–`C03`, `C05`, `C07`–`C09` |
| False `clippy::disallowed_methods` from root `clippy.toml` | **21** unique | `std::process::Command::*` across `rover-base`, `rover-core`, `rover-ide`, `rover-test-harness`, `rover-toml` | `C01` |
| `cargo fmt --all -- --check` diff hunks (`rover/`) | **470** hunks (**188** files) | `rover-ide` (155/65), `rover-lsp` (110/20), `rover-core` (103/56), `rover-tests` (49/21), `rover-toml` (42/17) | `C02`, `C03`, `C05`, `C07`–`C09` |
| Unused `[dependencies]` in `rover/crates/*/Cargo.toml` | **49** crate deps + **2** workspace deps (`md-5`, `sha2`) | Hidden by `unused_dependencies = "allow"` in `rover/Cargo.toml` | `C01` |
| Private `dead_code` / zero-use `pub` items | **12** `dead_code` + **32** zero-use `pub` (of **724** single-file `pub`) | `rover-ide` (15 zero-use), `rover-core` (7), `rover-base` (5), `rover-lsp` (3), `rover-syntax` (2) | `C02`, `C03`, `C05`, `C07`–`C09` |
| Duplicated helper clusters (`rover/`) | **15+** clusters (**120+** copies) | `reformat` (20×), `SharedFix` (6×), `line_indent` (8×), `token_key` (8×), `shift_forward`/`backward` (7×/4×), `write_utf`/`read_u8` (4×) | `C02`, `C03`, `C06`, `C07` |
| Leftover `NOTES.md` shims / workarounds | **4** tracked | `or_db` (no `DbPsiPattern::or`), `CARGO_ICON = RsIcons::RUST`, unused `TomlSchema`, `annotator::format::format_parser` overlap | `C02`, `C03`, `C05`, `C07`, `C12` |
| Porting-process / stale comments in prod code | **146** Kotlin/IntelliJ refs + **67** TODO/FIXMEs | 13 `IntelliJ-Rust's ...` doc strings in `rover-lsp`, stale `ElevationService` TODOs in `rover-ide`, 3 duplicate test headers | `C02`, `C03`, `C05`, `C08` |
| Oversized non-generated files (≥2,000 LOC) | **21** in `rover/` + **3** in `rover_ui` | `harness.rs` (6,804), `rs_error_annotator.rs` (4,569), `json_runner.rs` (4,293), 5 `rover-core` files >3k LOC, 3 `rover_ui` files >2k LOC | `C04`, `C06`, `C09`, `C11` |
| Avoidable upstream Zed diff (`crates/languages/src/rust.rs`) | **650** lines (+341 / −309) | Free-function extraction avoidable by delegating to unit struct `RustLspAdapter` (~16 lines diff) | `C10` |
| Duplicated modal boilerplate (`crates/rover_ui`) | **6** helper clusters | `cancel_editor` (13×), `render_footer` (8×), `schedule_validation` (7×), `single_line_editor`/`render_input`/`icon_for_kind`/`buffer_for_uri` | `C11` |
| Outdated docs & `NOTES.md` | **7** docs + **3** `NOTES.md` | Historical pre-impl `DESIGN_REVIEW.md`, pre-P01–P08 `PERF.md`, future-tense `ARCHITECTURE.md`/`ZED_INTEGRATION.md`, no `rover/README.md` | `C12` |

---

## 1. Compiler Warnings, Clippy Findings & Formatting

### 1.1 `cargo check --workspace --all-targets` (`rover/`)
Measured at **277 raw warnings** (lib + test target replay), deduplicating to **143 unique warnings across 78 files**:

| Crate | Unique Warnings | Files | Breakdown |
|---|---:|---:|---|
| `rover-ide` | 71 | 42 | `unused_variables` (46), `unused_imports` (19), `dead_code` (4), `unused_mut` (1), `non_contiguous_range_endpoints` (1) |
| `rover-core` | 64 | 33 | `unused_imports` (32), `unused_variables` (30), `dead_code` (2) |
| `rover-tests` | 6 | 1 | `dead_code` (5), `unused_imports` (1) — all in `let_chains_tests.rs` (missing `#[cfg(test)]` on `mod let_chains_tests;` in `lib.rs`) |
| `rover-toml` | 2 | 2 | `unused_variables` (1), `dead_code` (1) |
| Other 7 crates | 0 | 0 | Clean under `cargo check` |

Top offending files:
- `rover/crates/rover-ide/src/actions/mover/rs_line_mover.rs` (18 warnings)
- `rover/crates/rover-core/src/dfa/borrowck/check_loans.rs` (9 warnings)
- `rover/crates/rover-core/src/psi/ext.rs` (8 unused glob imports such as `self::rs_alias::*`)
- `rover/crates/rover-core/src/types/ty.rs` (6 warnings)
- `rover/crates/rover-tests/src/let_chains_tests.rs` (6 warnings)
- `rover/crates/rover-ide/src/search/rs_find_usages_provider.rs` (4 warnings)

### 1.2 `cargo clippy --workspace --all-targets` (`rover/`)
Measured at **788 raw warnings**, deduplicating to **396 unique warnings across 217 files** (including the 143 rustc warnings above):

| Lint | Unique Count | Representative Example |
|---|---:|---|
| `unused_variables` | 77 | `rover-core/src/psi/ext/rs_enum_variant.rs:22` (`db`) |
| `unused_imports` | 52 | `rover-core/src/psi/ext.rs:153` (`self::rs_alias::*`) |
| `clippy::collapsible_if` | 36 | `rover-core/src/resolve/known_items.rs:50` |
| `clippy::disallowed_methods` | 21 | `rover-base/src/openapiext/command_line_ext.rs:226` (inherited from Zed root `clippy.toml`!) |
| `clippy::type_complexity` | 21 | `rover-core/src/psi/ext/rs_block.rs:32` |
| `clippy::new_without_default` | 17 | `rover-ide/src/template/postfix/match_postfix_template.rs:36` |
| `clippy::mutable_key_type` | 16 | `rover-core/src/resolve2/def_collector.rs:309` |
| `clippy::unneeded_struct_pattern` | 15 | `rover-core/src/mir/schemas/mir_category.rs:20` |
| `clippy::enum_variant_names` | 13 | `rover-core/src/psi/ext.rs:45` |
| `dead_code` | 12 | `rover-core/src/resolve/ref_/rs_lit_expr_reference_contributor.rs:745` |
| `clippy::redundant_closure` | 12 | `rover-core/src/psi/ext/rs_items_owner.rs:75` |
| `clippy::module_inception` | 8 | `rover-core/src/crate_.rs:1` |
| `clippy::question_mark` | 8 | `rover-ide/src/docs/rs_documentation_provider.rs:782` |
| `clippy::explicit_auto_deref` | 8 | `rover-ide/src/fixes/add_missing_supertrait_impl_fix.rs:142` |
| `clippy::wrong_self_convention` | 7 | `rover-core/src/resolve/impl_lookup.rs:827` |
| `clippy::chunks_exact_to_as_chunks`, `too_many_arguments`, `useless_conversion`, `needless_borrow` | 5 each | `hash_code.rs:139`, `preserved.rs:145`, `rs_chrono_format_completion_provider.rs:56`, `rs_completion_confidence.rs:48` |
| `clippy::manual_is_multiple_of`, `collapsible_match`, `if_same_then_else` | 4 each | `vfs.rs:271`, `rs_impl_item.rs:181`, `formatter/impl_/indent.rs:48` |
| Other (`double_ended_iterator_last`, `large_enum_variant`, `clone_on_copy`, `disallowed_names`, `cloned_ref_to_slice_refs`, `arc_with_non_send_sync`, etc.) | 31 | `rs_mod.rs:334`, `thir_expr.rs:220`, `rs_fmt_block.rs:129` |

**Root `clippy.toml` leakage**: `rover/` has no `rover/clippy.toml`, so running `cargo clippy` inside `rover/` walks up and loads Zed's root `clippy.toml`, which forbids `std::process::Command::{spawn, output, status, stdin, stdout, stderr}` with a suggestion to use `smol::process::Command`. Rover is synchronous and does not depend on `smol`. Every single one of the **21** `clippy::disallowed_methods` warnings in `rover/` is a false positive from this inheritance. Adding a minimal `rover/clippy.toml` (retaining `allow-private-module-inception = true` and the `serde_json::from_reader` performance ban, without the `smol` rule) eliminates all 21 cleanly.

**`#[allow(...)]` audit**: There are **0** crate-level `#![allow(...)]` suppressions in `rover/crates/` or `crates/rover_ui/`, and **90** targeted outer `#[allow(...)]` attributes across `rover/` (32 `clippy::too_many_arguments`, 13 `deprecated`, 9 `dead_code`, 8 `clippy::enum_variant_names`, etc.) and **0** in `crates/rover_ui/`.

### 1.3 Formatting (`cargo fmt --all -- --check`)
- **`rover/`**: **470 diff hunks across 188 files** (`rover-ide`: 155/65, `rover-lsp`: 110/20, `rover-core`: 103/56, `rover-tests`: 49/21, `rover-toml`: 42/17, `rover-cargo`: 5/4, `rover-syntax`: 3/3, `rover-test-harness`: 2/1, `rover-base`: 1/1).
- **Zed-side crates** (`rover_ui`, `languages`, `project`, `editor`, `lsp`, `language`): **0** diff hunks.

---

## 2. Unused Dependencies (`rover/Cargo.toml` & Crate Manifests)

`rover/Cargo.toml` currently suppresses dependency hygiene globally:

```toml
[workspace.lints.cargo]
unused_dependencies = "allow"
unused_workspace_dependencies = "allow"
```

Static cross-reference of every crate's `[dependencies]` against its Rust sources reveals **49 unused crate dependencies** across 10 crates:

| Crate | Count | Unused `[dependencies]` |
|---|---:|---|
| `rover-base` | 4 | `bitflags`, `smallvec`, `triomphe`, `unicode-ident` |
| `rover-cargo` | 6 | `bitflags`, `crossbeam-channel`, `smallvec`, `smol_str`, `toml_edit`, `triomphe` |
| `rover-core` | 3 | `md-5`, `sha2`, `unicode-ident` |
| `rover-db` | 4 | `anyhow`, `crossbeam-channel`, `serde_json`, `walkdir` |
| `rover-ide` | 5 | `bitflags`, `pulldown-cmark`, `rayon`, `smallvec`, `triomphe` |
| `rover-lsp` | 4 | `bitflags`, `smallvec`, `thiserror`, `triomphe` |
| `rover-syntax` | 2 | `indexmap`, `smallvec` |
| `rover-test-harness` | 8 | `rover-toml`, `anyhow`, `bitflags`, `smallvec`, `thiserror`, `tracing`, `tracing-subscriber`, `triomphe` |
| `rover-tests` | 5 | `anyhow`, `bitflags`, `smallvec`, `thiserror`, `triomphe` |
| `rover-toml` | 8 | `anyhow`, `dashmap`, `md-5`, `sha2`, `smallvec`, `toml_edit`, `triomphe`, `walkdir` |

In addition, in `rover/Cargo.toml` `[workspace.dependencies]`:
- **`md-5`** and **`sha2`** are unused by every crate in the entire workspace (only listed in `rover-core` and `rover-toml`, neither of which references them).
- **`rover-grammar-gen`**, **`rover-lsp`**, and **`rover-tests`** are leaf binary/test crates listed in `[workspace.dependencies]` with zero dependents. (Note: `tikv-jemallocator` IS used via `[target.'cfg(not(target_env = "msvc"))'.dependencies]` in `rover-lsp/Cargo.toml`.)
- Removing `rover-toml` from `rover-test-harness/Cargo.toml` also decouples the test harness from the TOML crate.

---

## 3. Dead Code & Over-Exposed `pub` Items

1. **Compiler-reported `dead_code`**: **12** unique warnings:
   - `rover-tests/src/let_chains_tests.rs` (5): `engine`, `typification`, `borrow_checker`, `LOOPS`, `LET_CHAIN_MIR` — caused solely by `mod let_chains_tests;` in `rover-tests/src/lib.rs:29` missing `#[cfg(test)]` (unlike the other 28 test modules in that file).
   - `rover-ide` (4), `rover-core` (2, e.g., `rs_lit_expr_reference_contributor.rs:745` `accepts_target`), `rover-toml` (1).
2. **Zero-use `pub` items** (defined as `pub fn`/`struct`/`enum`/`trait`/`type`/`const`/`static` and appearing **only once** in the entire `rover/` workspace — i.e., nowhere outside their own definition): **32 items**:
   - `rover-ide` (**15**): e.g. `word_selection::expand_to_whole_lines_with_blanks`, `IntentionInsideMacroExpansionEditorUnsupportedOperationException`, `docs::set_external_documentation_url`, `runconfig::utils::{clean_project, create_filters, BuildResult}`, `framework::annotator::injected_fragment_ranges`, `new_project::utils::make_default_run_configuration`.
   - `rover-core` (**7**): `resolve::processors::RsProcessor`, `resolve2::facade_update_def_map::force_rebuild_def_map_for_crate`, `macros::vfs_internals::ContentHashResult`, `macros::decl::macro_graph::MacroGraphNode`, `psi::rs_psi_tree_change_listener::RsPsiTreeChangeAdapter`, `psi::ext::psi_element::get_stub_descendants_of_type`, `lang_core::rs_psi_pattern::psi_element_with_context_name`.
   - `rover-base` (**5**): `openapiext::utils::{PLUGIN_ID, fully_refresh_directory}`, `stdext::collections::{optimize_list, replace_trivial_map, new_hash_map_with_expected_size}`.
   - `rover-lsp` (**3**): `protocol::TRIGGER_REFACTORING_COMMAND`, `convert::problem_diagnostic`, `handlers::console::INDENT_PROMPT`.
   - `rover-syntax` (**2**): `token_type::{RS_BYTE_STRING_LITERALS, RS_CSTRING_LITERALS}`.
3. **Single-file `pub` items** (never referenced from any other file across `rover/`, though used within their defining file or module): **724 items** (`rover-ide`: 296, `rover-core`: 239, `rover-base`: 47, `rover-cargo`: 35, `rover-lsp`: 32, `rover-syntax`: 29, `rover-toml`: 27, `rover-db`: 11, `rover-grammar-gen`: 8). Many are internal context structs (`MatchToIfLetIntentionContext`, `UnwrapToMatchIntentionContext`), unused platform skeletons (`CompositeModificationTracker`, `DumbService`, `NotificationAction`, `HighlightKind`, `CargoTomlJsonSchemaProviderFactory`), or internal `rover-lsp` helpers (`RefactoringSessions`, `SuggestedRefactorings`, `DIAGNOSTIC_SOURCE`) that should be `pub(crate)`, private, or removed. Note: keep `CONVENTIONS.md` public API items that external callers or tests may expect, and never remove traits brought in via `pub use self::*::*` without verifying with `cargo check --workspace --all-targets`.
4. **Dead test service in production crate**: `rover-cargo/src/util/test_unit_test_rustc_cache_service.rs` (93 lines) has **0** Rust callers anywhere in `rover/` (only mentioned in `META-INF/rust-core.xml`).

---

## 4. Duplicated Helpers & Leftover Shims

### 4.1 Copy-Pasted Helpers Across `rover/`
Parallel agents repeatedly wrote identical private helpers instead of sharing one utility:

| Helper / Type | Copies | Locations | Recommended Home |
|---|---:|---|---|
| `fn reformat(ctx, file_id, range)` | **20×** | `rover-ide/src/intentions/{match_to_if_let,unwrap_to_match,wrap_lambda_expr,nest_use_statements,...}_intention.rs` | `rover-ide/src/formatter/code_style_manager.rs` (or `framework::editing`) |
| `struct SharedFix(Arc<dyn LocalQuickFix>)` | **6×** | `rover-ide/src/annotator/{rs_error,rs_syntax_errors,rs_macro_expansion_highlighting_pass,rs_attr_error,...}.rs` | `impl LocalQuickFix for Arc<dyn LocalQuickFix>` (or one `SharedFix` in `framework::annotator`) |
| `fn line_indent(...)` | **8×** | `rover-ide/src/fixes/{add_async_attribute,add_definition_to_trait,create_struct_field_from_constructor,...}_fix.rs`, `template/postfix/` | `rover-ide/src/utils/` (or `framework::editing`) |
| `fn token_key(...)` / `fn add_to_holder(...)` | **8×** / **6×** | `rover-ide/src/annotator/` and `rover-ide/src/inspections/` | `rover-ide/src/framework/annotator.rs` |
| `fn shift_forward` / `shift_backward` / `offset` | **7×** / **4×** / **7×** | `rover-ide/src/{word_selection,commenter,typing}` & `rover-lsp/src/engine/join_lines.rs` | `rover-ide/src/utils/` (or `rover-base/src/text.rs`) |
| `fn commit` / `inserted_range` / `shift_range` / `spacing_edit` | **6×** / **5×** / **4×** / **4×** | `rover-ide/src/intentions/{add_impl,create_function}` & `fixes/{implement_display,add_missing_supertrait_impl}` | `rover-ide/src/framework/editing.rs` |
| `fn editor_for` / `delete_with_whitespace` / `find_common_parent` | **5×** / **4×** / **4×** | `rover-ide/src/refactoring/**`, `fixes/`, `typing/paste/` | `rover-ide/src/refactoring/` & `rover-ide/src/utils/` |
| `struct TrackedRange` / `struct NoRefactoringUi` | **4×** / **3×** | `rover-ide/src/{intentions,template/postfix,refactoring}` | `rover-ide/src/framework/refactoring.rs` |
| `fn write_utf` / `read_u8` / `invalid_data` | **4×** / **3×** / **5×** | `rover-toml/src/crates/local/crates_local_index_service_impl.rs`, `rover-core/src/resolve2/{file_modification_tracker,mod_collector_base}.rs`, `rover-core/src/macros/errors/macro_expansion_error.rs` | `rover-base/src/stdext/io.rs` (`IoDataInputExt` / `IoDataOutputExt`) |
| `fn is_whitespace` / `is_whitespace_or_comment` / `is_java_whitespace` | **9×** / **6×** / **4×** | `rover-ide/`, `rover-core/`, `rover-toml/` | `rover-syntax/src/token_type.rs` & `rover-base/src/stdext/` |
| `fn is_rust_file` | **4×** | `rover-lsp/src/engine/analysis.rs`, `rover-ide/src/refactoring/rs_downgrade_module_to_file.rs`, `rover-core/src/psi/rs_file.rs` | Already exists at `rover_base::constants::is_rust_file` |
| `struct ResetMock` / `struct Restore` | **4×** / **3×** | Test-mock RAII drop guards across `rover-ide/` and `rover-toml/` | Keep local or share a tiny generic `ScopeGuard` if helpful |

### 4.2 Leftover Shims & Workarounds from `NOTES.md`
- **`rover-toml/NOTES.md` — `or_db` workaround**: `rover-toml/src/resolve/cargo_toml_file_reference_provider.rs:113` defines a private `or_db` combinator solely because `rover_core::lang_core::DbPsiPattern` lacked an `or` method. Adding `DbPsiPattern::or` in `rover-core` removes the workaround cleanly.
- **`rover-ide/NOTES.md` — `CARGO_ICON` shim**: `rover-ide/src/runconfig/completion/cargo_command_completion_provider.rs:16` hardcodes `const CARGO_ICON: RsIcon = RsIcons::RUST;` pending a Cargo icon in `rover-base::icons`. Adding `RsIcons::CARGO` (`IconKind::Cargo`) resolves it.
- **`rover-toml/NOTES.md` — unused `TomlSchema` port**: `rover-toml/src/completion/toml_schema.rs` is kept as an unused port after `CargoTomlSchema` (`json_schema/cargo_toml_schema.rs`) replaced it for all completion and inspection paths. Verify tests and remove or gate if unused.
- **`rover-ide/NOTES.md` — `annotator::format::format_parser`**: Inspection shows that `rover-core/src/macros/builtin/format_parser.rs` (593 LOC) implements format-string scanning for name resolution / implicit captures (`NamedReference`, `FormatCapture`, `scan_format_string`), whereas `rover-ide/src/annotator/format/format_parser.rs` (608 LOC) implements full diagnostic/annotator format-specifier parsing (`ParameterMatchInfo`, `FormatParameter`, `parse_parameters`, `check_syntax_errors`, `build_parameters`). Because these two modules serve distinct layers (only sharing minor helpers like `is_java_whitespace` and `parse_rust_string_characters`), `rover-ide`'s `format_parser` is **not** a drop-in duplicate of `rover-core`'s — `rover-ide/NOTES.md` should be updated to reflect that accurately rather than forcing an invasive merge.

---

## 5. Naming, `CONVENTIONS.md` Compliance & Comment Hygiene

### 5.1 What Already Conforms Well
- **0** `mod.rs` files anywhere in `rover/crates/` or `crates/rover_ui/`.
- **0** `type Project` aliases and **0** `camelCase` function names in production `rover/` code.
- **0** `todo!()` or `unimplemented!()` macros in production `rover/` code.
- **0** malformed or broken `//! Ported from intellij-rust:` headers across **1,502** headers (**1,498** unique Kotlin files).
- Only **4** Kotlin files are claimed by >1 Rust file:
  - `StubImplementations.kt` → `stub_implementations.rs` + `stub_builder.rs` (intentional split; keep on primary `stub_implementations.rs`).
  - `RsEscapesLexerTestCase.kt`, `RsRestartLexingTestCase.kt`, `RsDocRemoveDecorationTest.kt` → claimed by both `rover-syntax/src/{lexer,doc_syntax}/tests.rs` and their dedicated files in `rover-tests/src/core/...` (remove the 3 duplicate claims from `rover-syntax`).

### 5.2 Comment, Logging & Porting-Process Cruft
- **146** comments in production `rover/` code reference Kotlin / `intellij-rust` / IntelliJ class names:
  - Notably **13** doc comments in `rover-lsp/src/{state,config,handlers*,engine/*}.rs` read `..., IntelliJ-Rust's RsExternalLinterWidget` / `CargoProjectTreeStructure` / `ToggleFeatureAction` — replace with self-contained Rust doc comments describing what Rover does.
  - **60** in `rover-ide` and **59** in `rover-core` explain Kotlin/IntelliJ divergences rather than Rust semantics.
- **67** `TODO`/`FIXME`/`HACK` comments in production code (`rover-core`: 41, `rover-ide`: 26), including stale IntelliJ-Platform-only TODOs that will never apply to Rover:
  - `rover-ide/src/runconfig/cargo_test_run_state.rs:114`: `// TODO: always pass with_sudo when com.intellij.execution.process.ElevationService`
  - `rover-ide/src/runconfig/command/cargo_command_configuration.rs:182`: `// TODO: remove when ElevationService supports error stream redirection`
- **Stray stdio output in library code** (forbidden by `CONVENTIONS.md` §2.14 because `rover-lsp` reserves stdout for JSON-RPC):
  - `rover-base/src/stdext/profiling.rs:225,242,247`: 3 `eprintln!` calls (replace with `tracing::info!` / `tracing::debug!`).
  - `rover-syntax/src/parser/tests.rs:182`: `eprintln!("intellij-rust parser fixtures not found, skipping")`; lines 590/593 are Rust code snippets inside parser test inputs (verify and keep test inputs intact).
- **Bare `.unwrap()` in production code**: Only **6** true non-test `.unwrap()` calls in production `rover/` code (`rover-ide`: 4, `rover-base`: 2; the 43 in `rover-cargo/src/project/workspace/stdlib_sources.rs` are inside `#[cfg(all(test, unix))]`).

---

## 6. Test-Only Code in Production Paths

- **`is_unit_test_mode()`**: **119** occurrences across 7 production crates (`rover-ide`: 60, `rover-core`: 37, `rover-cargo`: 11, `rover-base`: 4, `rover-toml`: 3, `rover-db`: 2, `rover-lsp`: 2). Most are faithful ports of IntelliJ's `isUnitTestMode` (e.g., skipping network calls in `crates_io_api.rs`, disabling persistent disk caches in `rover-lsp/src/engine/project.rs`, keeping macro expansion synchronous in tests) and **must be preserved** to avoid changing test or production behaviour.
- **Test service implementations compiled into production crates**:
  - `rover-cargo/src/util/test_unit_test_rustc_cache_service.rs` (93 LOC): **completely dead** (0 callers) → remove in `C02`.
  - `rover-cargo/src/project/model/impl_/test_cargo_projects_service_impl.rs` (996 LOC) and `rover-toml/src/crates/local/test_crates_local_index_service_impl.rs` (76 LOC): actively used by `rover-test-harness` and `rover-tests`. Keeping them exported (or eventually behind a `test-support` Cargo feature) avoids breaking the harness; no invasive feature gating is needed in this cleanup phase.
- **`rover-tests/src/lib.rs:29`**: `mod let_chains_tests;` is compiled into the non-test `rover-tests` library target without `#[cfg(test)]`, causing 6 warnings → gate with `#[cfg(test)]` in `C09`.

---

## 7. Overly Large Files

Excluding generated code (`generated_parser.rs` 10,545 LOC, `nodes.rs` 8,546 LOC), `rover/` has **40** hand-written files ≥1,500 LOC, **21** ≥2,000 LOC, and **8** ≥3,000 LOC. `crates/rover_ui` has **3** files ≥2,000 LOC.

| Lines | File | Natural Split Seams | Task |
|---:|---|---|---|
| 6,804 | `rover/crates/rover-test-harness/src/harness.rs` | 113 `impl` blocks for distinct `*TestBase` structs (completion, annotator, inspection, intention, refactoring, resolve, type inference, formatting, etc.) → `harness/*.rs` | `C09` |
| 4,569 | `rover/crates/rover-ide/src/annotator/rs_error_annotator.rs` | Distinct diagnostic check families (items, functions/impls, types/generics, expressions/patterns, attributes/cfg, visibility/unsafe) → `rs_error_annotator/*.rs` | `C06` |
| 4,293 | `rover/crates/rover-test-harness/src/json_runner.rs` | Corpus loading/schema (`corpus.rs`), driver registry (`drivers.rs`), test execution/dispatch (`dispatch.rs`) → `json_runner/*.rs` | `C09` |
| 3,538 | `rover/crates/rover-core/src/resolve/name_resolution.rs` | Lexical/scope lookup, method/associated-item lookup, macro/path resolution, visibility/filtering → `name_resolution/*.rs` | `C04` |
| 3,329 | `rover/crates/rover-core/src/resolve/impl_lookup.rs` | Trait selection, fulfillment/obligations, coercion/deref, builtin trait impls → `impl_lookup/*.rs` | `C04` |
| 3,279 | `rover/crates/rover-core/src/types/infer/type_inference_walker.rs` | Expressions, patterns, calls/methods, paths/fields, closures/loops → `type_inference_walker/*.rs` | `C04` |
| 3,255 | `rover/crates/rover-core/src/mir/mir_builder.rs` | Expressions, statements/blocks, match/pattern compilation, drops/scopes → `mir_builder/*.rs` | `C04` |
| 3,033 | `rover/crates/rover-core/src/types/infer/type_inference.rs` | `RsInferenceResult`/`Data`, `RsInferenceContext`, unification/coercion, diagnostics → `type_inference/*.rs` | `C04` |
| 2,385 | `crates/rover_ui/src/repl_panel.rs` | Session/state model, command history/execution, GPUI view rendering → `repl_panel/*.rs` | `C11` |
| 2,080 | `crates/rover_ui/src/protocol.rs` | Cargo, refactoring, console/REPL, project/creation, diagnostics/status message groups → `protocol/*.rs` | `C11` |
| 2,006 | `crates/rover_ui/src/cargo_panel.rs` | Tree/model state, actions/RPC, GPUI view rendering → `cargo_panel/*.rs` | `C11` |

When splitting any file ported from Kotlin, **keep the `//! Ported from intellij-rust:` header on the parent `<stem>.rs` file** and re-export all public items from `<stem>.rs` so module paths and traceability remain 100% unchanged.

---

## 8. Zed-Side Integration Audit

Across all **61** non-`rover/` files changed vs upstream Zed (`+25,983 / -399` LOC):

### 8.1 Upstream Zed Touchpoints
- **Already clean & minimal**:
  - `crates/collab/src/rpc.rs` (+1), `crates/language/src/{language.rs,task_context.rs}` (+7, +5), `crates/languages/src/lib.rs` (+8), `crates/project/src/lsp_store.rs` (+6), `crates/project/src/project.rs` (+38), `crates/project/src/lsp_store/rust_analyzer_ext.rs` (+39/−28), `crates/proto/` (+26), `crates/zed/` (+14), `crates/editor/src/{code_lens.rs,lsp_ext.rs,runnables.rs}` (+52, +54, +41), `crates/lsp/src/lsp.rs` (+252/−7, mostly unit tests).
  - **0** clippy warnings and **0** `cargo fmt` diffs across `rover_ui`, `languages`, `project`, `editor`, `lsp`, `language`, `proto`.
- **Avoidable large upstream diff in `crates/languages/src/rust.rs` (`+341 / -309` = 650 lines)**:
  - `Z03` moved the bodies of `process_diagnostics`, `diagnostic_message_to_markdown`, `label_for_completion`, and `label_for_symbol` (~300 lines) out of `impl LspAdapter for RustLspAdapter` into `pub(crate)` free functions so `crates/languages/src/rover.rs` could call them.
  - Because `RustLspAdapter` is a zero-sized unit struct (`pub struct RustLspAdapter;`), `RoverLspAdapter` can delegate directly to `RustLspAdapter.process_diagnostics(...)`, `RustLspAdapter.diagnostic_message_to_markdown(...)`, `RustLspAdapter.label_for_completion(...).await`, and `RustLspAdapter.label_for_symbol(...).await`!
  - Restoring those 4 methods in place shrinks the upstream diff on `crates/languages/src/rust.rs` from **650 lines down to ~16 lines**, eliminating the largest rebase conflict surface in the Zed fork (`C10`).
- **`crates/editor/src/rust_analyzer_ext.rs` (`+465 / -29`)**: Only 12 production lines changed; 453 inserted lines are unit tests verifying `rover` support. Keep the tests intact and verify style/idioms (`C10`).

### 8.2 `crates/rover_ui` (`23` files, `22,578` LOC)
- **Zero clippy warnings, zero `#[allow(...)]`, zero `cargo fmt` diffs, zero unused deps** in `Cargo.toml`.
- **Duplicated modal boilerplate across 12+ modal views**:
  - `fn cancel_editor(...)`: **13 identical copies** across `macro_expansion.rs`, `new_crate_modal.rs`, `new_project_modal.rs` (2×), `ssr_modal.rs`, and 7 `refactoring/*_modal.rs` files.
  - `fn render_footer(...)`: **8 copies** across `ssr_modal.rs` and 7 refactoring modals.
  - `fn schedule_validation(...)`: **7 copies** across `new_crate_modal.rs`, `new_project_modal.rs`, and 5 refactoring modals.
  - `fn single_line_editor` & `fn render_input` (2×), `fn icon_for_kind` (2×), `fn buffer_for_uri` (2×).
  - Consolidating these into a shared `crates/rover_ui/src/modal_utils.rs` removes hundreds of lines of copy-pasted GPUI modal wiring (`C11`).
- **Large panel/protocol files**: `repl_panel.rs` (2,385 LOC), `protocol.rs` (2,080 LOC), `cargo_panel.rs` (2,006 LOC) should be split into focused submodules (`C11`).
- **Uncompiled e2e tests in `rover_ui.rs`**: Lines 80–670 (**591 lines**) are gated behind `#[cfg(all(test, feature = "test-support"))]`, but `crates/rover_ui/Cargo.toml` defines neither a `test-support` feature nor `[dev-dependencies]` with `test-support` (enabling them requires editing root `Cargo.lock`). Keep them intact and document the `test-support` feature requirement clearly; do not silently delete them.

---

## 9. Outdated Documentation & `NOTES.md` Files

- **Missing entry point**: There is no `rover/README.md` summarizing workspace crates, build/test/bench commands, and docs.
- **`rover/docs/DESIGN_REVIEW.md`** (281 lines): Pre-implementation Phase 0 review listing P0/P1 blockers that were all fixed before implementation — needs a clear "Historical (Resolved)" banner at the top so a new maintainer doesn't think `PsiNode` identity is still broken.
- **`rover/docs/PERF.md`** (244 lines): Still reads as a pre-optimization plan against Scoreboard v1 (2026-12-11) even though `P01`–`P08` have already landed — add a status banner pointing to the post-optimization commits and `rover/tools/bench/scoreboard.sh`.
- **`rover/docs/ARCHITECTURE.md`** (327 lines) & **`rover/docs/ZED_INTEGRATION.md`** (915 lines): Still contain pre-implementation future-tense phase references (`F01`–`F15`, `Phase 5`, `Z01`–`Z16`, free-function extraction in `rust.rs`) — refresh to describe the implemented architecture and cleaned-up `rust.rs` delegation.
- **`rover/crates/{rover-core,rover-ide,rover-toml}/NOTES.md`**: Remove resolved shims (`CARGO_ICON`, `or_db`, `TomlSchema`) and clarify `annotator::format::format_parser` vs `rover-core`'s `format_parser`.

---

## 10. Cleanup Execution Plan (`rover/plan/cleanup_tasks.json`)

The 12 tasks execute in **5 waves** with **strictly non-overlapping scopes** within every parallel wave:

- **Wave 1 (3 tasks in parallel)**:
  - `C01-workspace-clippy-config-and-deps` (`rover/clippy.toml`, `rover/Cargo.toml`, `rover/Cargo.lock`, `rover/crates/*/Cargo.toml`)
  - `C10-zed-minimal-upstream-diff` (`crates/languages/src/{rust,rover}.rs`, `crates/editor/src/rust_analyzer_ext.rs`, `crates/project/src/lsp_store/rover_ext.rs`)
  - `C11-zed-rover-ui-dedup-and-split` (`crates/rover_ui/src`)
- **Wave 2 (3 tasks in parallel, after `C01`)**:
  - `C02-base-db-syntax-cargo-cleanup` (`rover/crates/{rover-base,rover-db,rover-syntax,rover-cargo}/src`)
  - `C08-lsp-cleanup-and-comments` (`rover/crates/rover-lsp/src`)
  - `C09-tests-and-harness-cleanup` (`rover/crates/{rover-test-harness,rover-tests}/src`)
- **Wave 3 (2 tasks in parallel, after `C02`)**:
  - `C03-core-warnings-deadcode-and-shims` (`rover/crates/rover-core/src`)
  - `C05-ide-warnings-deadcode-and-comments` (`rover/crates/rover-ide/src`)
- **Wave 4 (3 tasks in parallel)**:
  - `C04-core-split-large-files` (after `C03`, 5 largest `rover-core` files + submodule dirs)
  - `C06-ide-deduplicate-helpers-and-split-error-annotator` (after `C05`, `rover/crates/rover-ide/src`)
  - `C07-toml-cleanup-and-shims` (after `C03`, `rover/crates/rover-toml/src`)
- **Wave 5 (1 task, after all code cleanups)**:
  - `C12-docs-and-notes-refresh` (`rover/README.md`, `rover/docs/*.md`, `rover/crates/*/NOTES.md` + final full-workspace clippy/fmt/test gate)
