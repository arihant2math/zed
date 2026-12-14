# Hover and inlay hint latency tail (P15)

Positions part of the scoreboard (`bench.py run --stop-after positions`: startup, opening the sampled files, the
per-file requests and the hover / definition / signature help positions) on ripgrep, serde, tokio, clap and
rustlings-sol, plans of `bench.py prepare` in `/tmp/s3-qa`, rover only (rust-analyzer: round 2 numbers, hover
p50 / p95 1.1 / 1.9 ms, inlay hints 4.3 / 32.9 ms). Release builds with frame pointers and line tables, glibc
defaults, 96 CPUs, load average 5-12. One run per binary and project, back to back.

- `base`: worktree HEAD `643b3d38e9`.
- `warm`: this change, first run of the project: the persistent syntax cache is empty.
- `final`: this change, second run: library trees are decoded from the persistent syntax cache.

| Metric (5 projects pooled) | base | warm | final |
|---|---:|---:|---:|
| hover p50 (ms) | 1.21 | 1.14 | 1.16 |
| hover p95 (ms) | 4.56 | 4.75 | 2.80 |
| inlay hints p50 (ms) | 5.96 | 3.18 | 3.53 |
| inlay hints p95 (ms) | 37.4 | 21.3 | 21.3 |

Per project, base → final: hover p95 ripgrep 3.40 → 2.12, serde 5.23 → 2.36, tokio 4.64 → 3.70, clap 4.56 → 2.82,
rustlings-sol 4.45 → 3.00 ms; inlay hints p95 ripgrep 61.7 → 47.6, serde 31.1 → 21.4, tokio 23.8 → 16.7,
clap 43.0 → 39.2, rustlings-sol 6.4 → 2.4 ms. RSS after opening the sampled files is unchanged (±20 MiB).

Causes found with `perf` and per-phase timings of the hover handler:

- Hover spent 0.1-0.5 ms in the engine except when the declaration was in a file whose syntax tree was not
  loaded: parsing it (2-4.5 ms for `option.rs`, `vec/mod.rs`, `string.rs`, `sync.rs`) was the whole tail.
  Library trees are now kept in a persistent cache next to the stubs (`syntax-*.bin`); decoding a tree takes
  about a fifth of the parse (0.5 ms for `string.rs`).
- Only 32 syntax trees were kept loaded, and one whole-file inlay hint request loaded up to 30 (the files of
  every type in a hint, for the click target), so hover and diagnostics parsed the same files again and again.
  The limit is now 128 (rust-analyzer's parse LRU size), and type hints find the name of a declaration whose
  tree is not loaded by lexing its start; this was a quarter of the inlay hint time.

The remaining hover outliers: serde `identifier.rs:333` (23 ms, the hanging module data of a function body with
`quote!` calls is evicted from the cache before the hover and computed again) and the first hover on a
declaration of a library file that is not in the persistent syntax cache yet.
