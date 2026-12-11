---
name: zed-rover-crates
description: "Build and test commands with timings, file locations and pitfalls for the Zed side of Rover: crates/rover_ui views, languages/src/rover.rs, project lsp_store/rover_ext.rs, editor hooks, and the matching rover/* methods in rover-lsp. Use when editing anything under crates/ outside rover/, adding a rover/* request or notification, wiring a feature into the Zed UI, or hitting root Cargo.lock or test-support problems."
---

# Working on the Zed-side Rover crates

Design: `rover/docs/ZED_INTEGRATION.md` (§1 adapter and settings, §2.3 every `rover/*` method, §3 one
subsection per `rover_ui` view, §3.1 the allowed upstream touchpoints). Read the subsection for your
view before coding. Follow the surrounding Zed code style; ignore Zed's AGENTS.md/CLAUDE.md for process rules.

## Two Cargo workspaces

| Code | Run cargo from | Typical check (measured, warm sccache) |
|---|---|---|
| `crates/rover_ui` | worktree root | `cargo test -p rover_ui --lib` (~80 s, 138 tests) |
| `crates/languages/src/rover.rs` | worktree root | `cargo test -p languages rover` (~55 s) |
| `crates/project/src/lsp_store/rover_ext.rs` | worktree root | `cargo test -p project rover_ext` (~125 s) |
| `crates/editor` (`rust_analyzer_ext.rs`, `code_lens.rs`, `runnables.rs`) | worktree root | `cargo test -p editor rust_analyzer_ext` (~90 s) |
| `rover/crates/rover-lsp` (server side) | `rover/` | `cd rover && cargo test -p rover-lsp` (~150 s, 79 tests) |

Zed talks to `rover-lsp` out of process; no Zed crate depends on a `rover/` crate. Never build the whole
Zed workspace or `-p zed` unless the task wires `crates/zed` (Z16 did `cargo check -p rover_ui -p zed`).
Lint the way the Z agents did: `cargo clippy -p rover_ui --tests` and `cargo fmt -p rover_ui -- --check`.

## Where things go

- Typed request/notification structs: `crates/rover_ui/src/protocol.rs` (client) must mirror
  `rover/crates/rover-lsp/src/protocol.rs` (server). Handlers: `rover/crates/rover-lsp/src/handlers.rs`,
  `handlers/*.rs`; engine calls: `rover/crates/rover-lsp/src/engine/*.rs`; init options: `rover-lsp/src/config.rs`.
  Changing a method means changing both sides. If your scope covers only one, put the other side's exact
  struct under REQUESTS.
- Sending from Zed: `RoverClient` (`crates/rover_ui/src/client.rs`) over `LspStore::request_custom` /
  `notify_custom` (`crates/project/src/lsp_store/rover_ext.rs`).
- Server-triggered client commands (`rover.triggerRefactoring`, `rover.configureCargoFeatures`): register with
  `Editor::register_custom_client_command` (`crates/editor/src/code_lens.rs`).
- New views: one module per view in `crates/rover_ui/src/`, `init` called from `rover_ui::init`
  (`crates/rover_ui/src/rover_ui.rs`). Modals implement `workspace::ModalView` and handle `menu::Cancel`/`menu::Confirm`.
- Keep upstream Zed files to the one-line hooks listed in ZED_INTEGRATION §3.1. Put logic in
  `rover_ext.rs`, `rover.rs` and `rover_ui`, so rebasing on upstream stays cheap.

## Gotchas

- **Root `Cargo.lock`.** Adding a crate or dependency rewrites the root `Cargo.lock`. Z06 failed 3 attempts
  because the lock file was outside its scope: the scope check rejected the kept file, and restoring it made
  the post-check rebase fail with "You have unstaged changes". If your task adds a dependency and the scope doesn't list
  `Cargo.lock`, report that in your first REQUESTS, not after the work is done.
- **No GPUI tests in rover_ui yet.** `crates/rover_ui/Cargo.toml` has no `[dev-dependencies]` with
  `test-support` and no `test-support` feature. `#[gpui::test]`/`TestAppContext` tests don't compile, and the
  e2e module in `rover_ui.rs` (`#[cfg(all(test, feature = "test-support"))]`) never runs. Existing tests are plain
  `#[test]`s on view state and request payloads. Enabling GPUI tests needs `gpui`, `project`, `workspace`, `editor`,
  `language`, `lsp`, `settings` with `features = ["test-support"]` as dev-dependencies. For `#[gpui::test]`
  semantics see `.agents/skills/gpui-test/SKILL.md`.
- No public linked-editing API in `Editor`: Z14 emulated in-place rename with multiple cursors.
- Server status: Zed's `experimental/serverStatus` with `quiescent: true` marks readiness. The QA harness
  (`rover/tools/qa`) relies on it, so don't change it without updating `qa.py`.
- Nothing here has run in a real Zed window (Z07-Z15 reports). If behaviour matters, say what you verified
  only through unit tests.
