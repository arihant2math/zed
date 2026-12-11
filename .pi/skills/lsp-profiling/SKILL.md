---
name: lsp-profiling
description: "Recipes for profiling and measuring rover-lsp and the engine: frame-pointer release builds, sudo perf attach, heaptrack via a wrapper, eu-stack thread dumps, RSS and latency from qa.py, latency.py and edit_loop.py, baselines, and noise control on the shared host. Use when something is slow, hangs, deadlocks or uses too much memory (OOM, RSS growth), or an optimization task needs before/after evidence."
---

# Profiling and measuring rover-lsp

Workloads come from `rover/tools/qa` (see the `realworld-qa` skill for `qa.py sample/run` arguments and
the `/tmp/qa` projects). The commands below were run as shown, from the worktree root, after:

```bash
qa=$PWD/rover/tools/qa; out=/tmp/$(basename $PWD)-prof; mkdir -p $out/logs   # slot-named scratch dir
(cd /tmp/qa && python3 $qa/qa.py sample serde $out/serde.positions.json)
```

## 1. Build for profiling (~90 s with sccache)

```bash
cd rover && RUSTFLAGS="-C force-frame-pointers=yes" CARGO_PROFILE_RELEASE_DEBUG=line-tables-only \
    cargo build --release -p rover-lsp
```

Use frame pointers, not DWARF unwinding: `perf --call-graph dwarf` on this binary stopped after one frame,
so inclusive costs were useless. Changing RUSTFLAGS rebuilds everything once, and the next plain build
rebuilds again. Measure timings with the same build flavour before and after.

## 2. CPU: attach perf to the running server

```bash
cd /tmp/qa && python3 $qa/qa.py run --server rover --binary $CARGO_TARGET_DIR/release/rover-lsp \
    --project serde --name serde --entry serde/src/lib.rs --positions $out/serde.positions.json \
    --log-dir $out/logs --out $out/serde.rover.json &
sleep 6; pid=$(pgrep -n -f "$CARGO_TARGET_DIR/release/rover-lsp")
cd $out && sudo perf record -F 499 -g -p $pid -o $out/perf.data -- sleep 10 && sudo chown $USER $out/perf.data
perf report -i $out/perf.data --children --stdio -g none --percent-limit 2 | grep -E '^ +[0-9]' | head -60
perf report -i $out/perf.data --no-children --stdio -g caller --percent-limit 1 | head -200
```

- `perf_event_paranoid` is 4, so unprivileged `perf record` fails; `sudo -n` works.
- Have sudo write to a new file in a directory you own. Under sticky `/tmp`, root can't overwrite
  a file another user owns ("failed to open ...: Permission denied").
- Pick the window: `sleep 6` skips startup. To profile startup, run `sudo perf record -g -- <binary>` via a
  wrapper (below), or attach right after spawn.
- Hot frames seen on serde: `PreorderWithTokens::next`, `SyntaxNode::child_element`, `RoverDb::file_stub`,
  `DashMap::_get` on `FileId`, `malloc`/`realloc`. Treat these as a starting point, not as conclusions.

## 3. Heap: heaptrack through a wrapper

heaptrack is installed (`/usr/bin/heaptrack`). The QA scripts spawn `--binary` directly, so wrap it:

```bash
printf '#!/bin/sh\nexec heaptrack -o %s/rover-lsp %s "$@"\n' $out $CARGO_TARGET_DIR/release/rover-lsp > $out/rover-lsp-ht
chmod +x $out/rover-lsp-ht
cd $qa/repro/q3 && python3 ../../repro.py --binary $out/rover-lsp-ht . src/features.rs
heaptrack_print -f $out/rover-lsp.zst | grep -A40 'PEAK MEMORY CONSUMERS'
```

heaptrack prints its own status lines to stdout, so the LSP client logs a `JSONDecodeError` traceback
at shutdown. That is harmless; the results and the profile are complete. `qa.py` RSS numbers are wrong
under the wrapper, because it samples the wrapper's pid. Use heaptrack for
attribution and unwrapped runs for RSS. Profiles grow quickly (~20 MB for a tiny crate), so keep runs short
(`--max-files`, a small project, or `edit_loop.py --rounds 2`).

## 3b. Hangs and deadlocks: dump every thread

```bash
sudo eu-stack -p $(pgrep -n -f "$CARGO_TARGET_DIR/release/rover-lsp") > $out/stacks.txt   # sudo: ptrace_scope is 1
```

Take two dumps a few seconds apart. Threads parked in the same lock or recursion in both dumps are the hang.
Corpus tests that time out at 30 s are often the same bug (R-065 fixed exponential const-generic impl
filtering, nested `vec![]` MIR and DefMap cancellation).

## 4. Numbers to report

| Metric | Source |
|---|---|
| time to ready, peak RSS, RSS at ready | `qa.py run` stdout line and `qa.py report $out` (`ready_s`, `peak_rss_mib`, `rss_at_ready_mib`) |
| completion median/p95/max, items, payload | `python3 $qa/latency.py $out` (per category) |
| RSS growth under edits | from `/tmp/qa`: `python3 $qa/edit_loop.py --binary ... --project serde --positions $out/serde.positions.json --rounds 4` |
| rust-analyzer reference | the same `qa.py run --server ra --binary $(rustup which rust-analyzer)` |

Baselines from RW5/RW6 (tokio/clap/serde): peak RSS 4-5 GiB vs 1.3-1.9 GiB for rust-analyzer; completion
p95 ~120 ms; ready on clap 19 s vs 3.6 s. Use them as the order of magnitude, and re-measure your own baseline.

## 5. Making before/after trustworthy

- The host runs ~35 agents. Check `uptime` and run before and after back to back, in the same session, with
  the same positions file. Repeat 3 times and report medians. RW6 saw inference tests time out only
  while another server was running.
- Build "before" without `git stash`. The stash list is shared by all worktrees (62 incidents). Instead:
  `git diff > $out/mine.patch && git checkout -- rover/crates`, build, `cp $CARGO_TARGET_DIR/release/rover-lsp $out/rover-lsp-base`,
  `git apply $out/mine.patch`, rebuild. Move new untracked files aside too if the base must not see them.
- glibc arenas inflate RSS on 96 cores (RW5 saw ~2× with `MALLOC_ARENA_MAX=2`). Say which allocator setting you measured with.
- Speed-ups must not change behaviour. Run `python3 ~/port/tools/noregress.py` (full corpus, ~35 min) or at
  least the affected corpus areas (`rover-corpus` skill). Caches that outlive an edit need the `rover-tests`
  `engine::incremental` stale-node test pattern (`rover/crates/rover-tests/src/engine/incremental.rs`).

## Known causes found so far

- Per-node `DashMap`s with default sharding (512 shards on 96 cores) → 1.9 GB (`rs_resolve_cache.rs` fix).
- Cached values for throwaway trees (completion file copies, expansions) never freed; the macro expansion
  cache never shrank (`rover-db/src/cache.rs`, `rover-core/src/macros/shared_cache.rs`).
- `didChange` re-parsed every function body to move cached values on the main loop (115 ms/edit), fixed
  by reusing unchanged green bodies (`rover-syntax/src/green.rs`).
- Completion returning 15k items. It is now capped at 500 and marked `isIncomplete`; out-of-scope items appear only after a
  typed prefix (`CompletionParameters::out_of_scope_items_limit`).
- Invalidating project-wide caches on every length-changing edit (RW4's stale-node fix) raised ripgrep peak RSS
  from 7.3 to 11.3 GiB. Node handles that keep their identity across edits would remove that cost.
  Before/after data from RW6: `rover/tools/qa/results/rw6/`.
