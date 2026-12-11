# Why test-fix tasks ended BLOCKED (state.db `events.kind='blocked'`, 101 events)

Read this when a test class resists an engine fix, or when you are retrying a class that an earlier
wave already reported as blocked.

## Counts by cause

| Cause | Events |
|---|---:|
| Fix needs `rover-tests` / `rover-test-harness` (outside the engine scope) | 65 |
| Installed toolchain (rustc/clippy 1.100) differs from what the test expects | 17 |
| Real-project checkouts missing, or an infinite profiling loop | 17 |
| `testcheck.py` threshold counts `ignored` tests | 2 |

## Classes blocked more than once (task-id prefix stripped)

RsAutoIndentMacrosTest 9, RsCommenterTest 7, RsCompletionTabOutTest 6, RsBuildDefMapTest 6,
RustCompilerErrorComparisonTest 5, MatchPostfixTemplateTest 5, RsSurroundWithTest 4,
ApplySuggestionFixTest 4, RsMoveTopLevelItemsTest 3, and 11 more at 2.
In wave 13 the only remaining `fail`s were RsCommenterTest (10), RsAutoIndentMacrosTest (7) and
RsCompletionTabOutTest (6). All three need an engine change and a harness change landed together.

## Harness-side causes seen repeatedly (and where they live)

| Symptom | File |
|---|---|
| quick-fix/intention looked up by exact name; Kotlin `findSingleIntention` matches by prefix | `rover-test-harness/src/harness.rs` (`apply_fix`) |
| `checkByText(text, ignoreWithoutQuickFix)` second argument dropped | `rover-test-harness/src/json_runner.rs` |
| `@ProjectDescriptor` inherited from a base class not applied, so no stdlib | `rover-test-harness/src/json_runner.rs` (test config) |
| resolve from a non-Rust file (`Cargo.toml`), string-literal references, injected (doctest) elements | `rover-tests/src/engine/resolve.rs` (`resolve_at`, `innermost_at`); `harness.rs` `resolve_at` |
| `<inject>` highlights, highlight filtering | `rover-tests/src/engine/highlight.rs` |
| typing/Enter/indent glue doesn't call the new engine API | `rover-tests/src/engine/typing.rs` |
| code-style option toggles (`LINE_COMMENT_ADD_SPACE`) | `rover-tests/src/engine/comment.rs` |
| tab-out tracker private to the tests | `rover-tests/src/engine/tab_out.rs` |
| multi-caret actions only see one caret | `rover-tests/src/engine/editing.rs`, `rover-test-harness/src/fixture.rs` |
| templates never finish in postfix tests | `rover-test-harness/src/harness.rs` (`RsPostfixTemplateTestBase`) |

These were fixed in batches by `HR-*` tasks; check `git log --oneline -- rover/crates/rover-test-harness rover/crates/rover-tests`
before assuming the gap still exists.

## Writing a REQUESTS entry the harness task can apply

The `HR-*` agents applied requests that contained:
- the file and function, and the replacement code (a unified diff or the whole function);
- the engine API the patch calls, and whether it is already on `rover` or only on your branch;
- the measured result with the patch applied temporarily ("18/19 pass with it, 8/19 without").

HR-11 and HR-12 had to reject requests because the engine API they called existed only on an unmerged
`attempt/T*/0` branch. If your harness patch depends on your own engine change, say so and name the
attempt branch, so both are merged together.

## Toolchain drift examples (machine: rustc 1.100.0)

- `vec!` / `thread_local!` expansion text changed (RsMacroExpansionTest, RsMacroGraphWalkerTest).
- `AsyncFn*` in the prelude (RsCompletionTest), `proc_macro::bridge` items removed (AutoImportFixStdTest).
- clippy spans and an extra `dead_code` warning (ApplySuggestionFixTest); `wasm32-wasi` target renamed
  (CargoWithToolchainCommandCompletionProviderTest).

The harness marks these with `register_toolchain_dependent(class, method, since, change)` in
`rover/crates/rover-tests/src/toolchain_dependent.rs`, which reports them `ignored`.
