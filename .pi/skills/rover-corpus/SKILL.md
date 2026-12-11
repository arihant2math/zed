---
name: rover-corpus
description: "Commands, JSONL report format and acceptance semantics of the ported intellij-rust test suite (corpus.sh, testcheck.py, noregress.py, wave baselines), a report-diff script, and the known dead ends of test-fix tasks. Use when asked to make a Kotlin test class pass, when testcheck or noregress fails, a pass count drops, tests time out or hit the memory limit, or a change needs a regression check. For `unsupported` tests (missing driver), test-harness-drivers has the details."
---

# Running and fixing the ported test suite

## 1. Reproduce (always first)

```bash
r=/tmp/$(basename "$PWD")-r.jsonl        # from the worktree root; slot-unique (all slots run as `ubuntu`)
bash rover/tools/corpus.sh $r RsCommenterTest    # first build ~100 s, then seconds per class
python3 rover/tools/corpus_summary.py $r --failures 20
```

- Run it with `bash`: `corpus.sh` has no executable bit (216 reports tripped over this).
- The filter is a substring of the Kotlin path or class; `A|B` runs both. Area filters work:
  `org/rust/ide/intentions`, `lang/core/resolve`, `ompletion`.
- It always builds all five `rover-tests` binaries (custom `corpus` profile, separate from `cargo test`),
  so a compile error anywhere in `rover-tests` gives "corpus run produced no report".
- Env: `ROVER_CORPUS_TIMEOUT` (s, default 30), `ROVER_CORPUS_MEMORY_MB` (default 8192),
  `ROVER_CORPUS_JOBS` (default all cores), `ROVER_REAL_PROJECTS_DIR`.
- A full unfiltered run takes ~35 min. Don't wait on one inside a test-fix task: 8 test-fix attempts hit the
  150-min task timeout, several while waiting on corpus runs. Use area filters.

Each report line: `{"kotlin", "class", "method", "outcome", "message"}`. Outcomes:
`pass`, `fail` (assertion, or a panic in harness code), `panic` (panic in engine code), `timeout`,
`unsupported` (the harness can't drive it, e.g. "no driver for `X.doTest`"; see the
`test-harness-drivers` skill), `ignored` (dropped by design, toolchain-gated, or missing real-project data).

## 2. Find the divergence

1. Fixture as the harness sees it: `rover/testdata/intellij/<kotlin path with .json instead of .kt>` (`methods[].calls[].args`,
   `helpers`, `base_classes`, `fully_literal`). Kotlin source: `~/src/intellij-rust/<kotlin path>`.
2. Find the driver: `grep -rn '"<Class or base class>"' rover/crates/rover-tests/src rover/crates/rover-test-harness/src`.
   Drivers call platform glue in `rover/crates/rover-tests/src/engine/*.rs` (typing, completion,
   highlight, resolve...), which calls `rover-ide` / `rover-core`.
3. Read the Kotlin implementation the test exercises (`~/src/intellij-rust/src/main/kotlin/...`)
   and compare with the Rust file whose `//! Ported from intellij-rust:` header names it:
   `grep -rln 'Ported from intellij-rust: .*Foo.kt' rover/crates`.
4. Read `.pi/skills/kotlin-port-divergences/SKILL.md` before fixing: the same divergence classes
   recur (missing post-edit reformat in 124 of 490 test-fix reports).

## 3. Classify before you sink hours into it

101 test-fix tasks ended BLOCKED; most were known causes that were retried wave after wave.
Decide early which class you are in (details and evidence in [references/blocked-causes.md](references/blocked-causes.md)):

| Cause (blocked count) | Sign | What to do |
|---|---|---|
| Fix lives in `rover-tests` / `rover-test-harness` (65) | the wrong step is in `rover-tests/src/engine/*.rs` or a driver | Make every engine-side change, prove the harness patch works by applying it temporarily, revert it, put the exact diff under REQUESTS |
| Toolchain drift (17) | expectation mentions an older std/clippy output; machine has rustc 1.100 | Not an engine bug; say so. Harness tasks gate it with `register_toolchain_dependent` |
| Real-project data missing (17) | `RsBuildDefMapTest`, `RsProfile*`, `RustCompilerErrorComparisonTest`: "Can't open project" | Needs `rover/testdata/real_projects` or `ROVER_REAL_PROJECTS_DIR`; profile tests loop forever by design |
| Threshold counts ignored tests (2) | `testcheck` total excludes `ignored` | Report the arithmetic; don't un-ignore tests |

Engine changes of a BLOCKED attempt are never merged; they survive only on `attempt/<task>/<n>` branches
(`git branch -a | grep attempt/<task>`; `git diff refs/heads/rover...attempt/<task>/<n>`). Reuse them
when you are retrying. RsCommenterTest, RsAutoIndentMacrosTest and RsCompletionTabOutTest each stayed
blocked for 7 waves because the engine half and the harness half never landed together; name both halves
and the attempt branch in REQUESTS.

## 4. Verify

```bash
python3 ~/port/tools/testcheck.py --filter RsCommenterTest \
    --kotlin src/test/kotlin/org/rust/ide/commenter/RsCommenterTest.kt --min-pass 13 --min-total 19
python3 .pi/skills/rover-corpus/scripts/compare_reports.py $r            # vs the latest wave
python3 .pi/skills/rover-corpus/scripts/compare_reports.py NEW.jsonl BASE.jsonl --only lang/core/resolve
```

- `testcheck.py` counts only rows whose `kotlin` equals `--kotlin`; `total` excludes `ignored`.
- `noregress.py` runs the *full* corpus with 16 jobs and 4096 MB, then fails if any test that passed in
  the latest `~/port/reports/waveN.jsonl` doesn't pass now. A load-induced timeout counts as a loss.
- Check the area you touched for regressions with `compare_reports.py` (exit 1 on any pass→non-pass).
  It compares against the latest wave report, so you don't need a baseline run of your own.

## Gotchas

- Never use `git stash` for a baseline. The stash list is shared by all worktrees; 62 reports
  describe popping another slot's work. If you need a clean baseline run:
  `git diff > /tmp/<slot>-mine.patch && git checkout -- <files>`, run, then `git apply /tmp/<slot>-mine.patch`
  (move new untracked files aside too). Usually the latest wave report is baseline enough.
- Timeouts and "memory limit" failures under machine load are common (47 reports). Rerun just that
  class with `ROVER_CORPUS_TIMEOUT=120` before chasing them. Runs flip on their own for
  `CargoTestRunnerTest` doctests and `CargoGeneratedItemsResolveTest`.
- When a temporary harness patch proves a fix, revert it with `git checkout -- <file>` and
  check that `git status` lists only in-scope paths. The orchestrator rejects out-of-scope files.
- Hand-written regression tests go in `rover/crates/rover-tests/src/*_tests.rs` (`#[cfg(test)]` modules
  in `lib.rs`); run them with `cd rover && cargo test -p rover-tests --lib <module>`.
- Shared files `rover-test-harness/src/json_runner.rs` (74 rebase conflicts), `harness.rs` (23) and
  `rover-tests/src/lib.rs` (23) conflict constantly; keep your diff there minimal.
