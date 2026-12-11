---
name: realworld-qa
description: "Commands of rover/tools/qa (qa.py, repro.py, diagnostics.py, panics.py, repro crates) that run rover-lsp and rust-analyzer on ripgrep, serde, tokio, clap and rustlings, plus the regression-test template for fixes. Use for false-positive diagnostics on code that cargo check accepts, completion or goto misses vs rust-analyzer, server panics, or tasks citing QA_REALWORLD.md. For speed or memory work, use lsp-profiling instead."
---

# Real-world QA against rust-analyzer

Read the latest `# Q<n>` section of `rover/docs/QA_REALWORLD.md` first; it lists the open problem
categories with counts and repro files. The method is in its §2, and the full rerun recipe in "Q3.6 Repeating the Q3 run".

## 1. Build the server you are measuring

```bash
cd rover && cargo build --release -p rover-lsp      # ~80 s warm; binary: $CARGO_TARGET_DIR/release/rover-lsp
```

Always rebuild from your tree before measuring. RW1 found that its "before" binary was stale and already contained the fix.

## 2. Reproduce small first

```bash
cd rover/tools/qa/repro/q3 && python3 ../../repro.py --binary $CARGO_TARGET_DIR/release/rover-lsp . src/cfg_unix.rs
python3 rover/tools/qa/repro.py --server ra --binary $(rustup which rust-analyzer) PROJECT FILE...   # same view from RA
```

`repro.py` opens each file and prints its diagnostics. A `$0` marker in a file triggers completion, hover and
goto at that spot. Repro crates: `rover/tools/qa/repro/{diagnostics,completion,proc_macro_crate,q3}`. Add
a new file to one of them (it must still pass `cargo check --all-targets`; every rover error on it is
then a false positive). Pass `--init-options '{"cargo":{"features":"all"}}'` to check feature-gated code.

## 3. One project, both servers (~1-2 min each on serde)

Clones live in `/tmp/qa` (ripgrep, serde, tokio, clap, rustlings, rustlings-sol). If they are missing,
`rover/tools/qa/run_all.sh /tmp/qa` recreates them, but it then runs everything (~25-30 min).

```bash
qa=$(git rev-parse --show-toplevel)/rover/tools/qa; out=/tmp/$(basename $(git rev-parse --show-toplevel))-qa
mkdir -p $out/logs && cd /tmp/qa
python3 $qa/qa.py sample serde $out/serde.positions.json        # seeded, reproducible
python3 $qa/qa.py truth  serde $out/serde.positions.json
common=(--project serde --name serde --entry serde/src/lib.rs --positions $out/serde.positions.json --log-dir $out/logs)
python3 $qa/qa.py run --server rover --binary $CARGO_TARGET_DIR/release/rover-lsp "${common[@]}" \
    --out $out/serde.rover.json --diagnostics
python3 $qa/qa.py run --server ra --binary $(rustup which rust-analyzer) "${common[@]}" --out $out/serde.ra.json
python3 $qa/qa.py report $out           # JSON per project: hit %, latency, RSS, goto agreement
python3 $qa/diagnostics.py $out         # rover diagnostics grouped by message (needs --diagnostics)
python3 $qa/panics.py $out/logs         # panic signatures from the server logs
```

The project argument is relative to the cwd, and so is `--entry` (relative to the project). Entry files
for the other projects are in `run_all.sh`. tokio and clap use `--max-files 200`.

## 4. Fix, test, re-measure

1. Find the Kotlin original of the code involved and check what intellij-rust does
   (e.g. it skips error annotators in cfg-disabled code). Many false positives come from Kotlin
   tables frozen in 2023: tool attribute namespaces, editions, prelude contents, `expr_2021`.
2. Add a regression test that fails without the fix. Use the harness bases, not a bare `RoverDb`
   unit test: bare dbs have no crate graph service, so `super_mods` and similar calls panic (RW1). Template:
   `rover/crates/rover-tests/src/diagnostic_attribute_tests.rs` (`RsResolveTestBase` / `RsInspectionsTestBase`
   + `RoverEngine`). Register the module as `#[cfg(test)] mod ...;` in `rover/crates/rover-tests/src/lib.rs`, then
   run `cd rover && cargo test -p rover-tests --lib <module>`.
3. Check the ported corpus in the touched area (see the `rover-corpus` skill). Fixes for LSP-only
   symptoms can break corpus classes that assert the 2023 behaviour.
4. Re-measure the affected project with the same positions file, before and after, back to back.
   Report a table with counts (errors by category, hit %, panics).

## Gotchas

- The machine is shared by dozens of agents (load average 12-250). Compare ratios to rust-analyzer
  or same-session before/after runs, never absolute seconds from different sessions.
- Rover enables only default Cargo features. Errors inside `Conditionally disabled` ranges were 70% of the
  Q3 false errors. Check whether a diagnostic sits in disabled code before blaming resolve.
- Every QA run starts a fresh server; kill strays with `pkill -f "$CARGO_TARGET_DIR/release/rover-lsp"`
  if a run is interrupted (each one holds 2-12 GiB).
- Write outputs under a slot-named directory (`$out` above): every slot runs as `ubuntu`, so `/tmp/$USER-*`
  collides. `/tmp/qa` is shared input; don't write into it.
- `QA_REALWORLD.md` and `rover/docs` are usually outside your scope. Put the numbers in your report
  and ask for the doc update under REQUESTS.
