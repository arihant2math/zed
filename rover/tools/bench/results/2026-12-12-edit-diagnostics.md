# Edit-to-diagnostics before/after (P11-edit-to-diagnostics)

`micro.py edit-loop` (the scoreboard's edit workload: 8 open documents, 200 one-character edits 50 ms apart in
a string literal of the largest file, every 10th timed, then 10 seeded errors), rover-lsp release builds with
frame pointers of the worktree base (`12c0dceca3`) and of this change, run back to back on 2026-12-12, default
allocator settings, load average 5-15 (shared host). Milliseconds from `didChange` to the first
`publishDiagnostics` of that version.

| project | edited file | edit p50 before / after | edit p95 before / after | seeded p50 before / after | seeded p95 before / after |
|---|---|---:|---:|---:|---:|
| ripgrep | `crates/core/flags/defs.rs` | 166.4 / **65.6** | 175.0 / **83.1** | 310.9 / **29.5** | 2075.3 / **36.7** |
| serde | `serde/src/private/de.rs` | 1201.4 / **44.6** | 1245.9 / **58.2** | 603.1 / **23.2** | 2441.3 / **29.1** |
| tokio | `tokio/src/net/udp.rs` | 638.3 / **41.1** | 712.5 / **47.3** | 98.1 / **24.2** | 502.0 / **76.8** |
| clap | `clap_builder/src/builder/command.rs` | 2224.7 / **25.0** | 2729.8 / **40.1** | 165.5 / **28.4** | 1892.4 / **41.8** |
| rustlings-sol | `solutions/18_iterators/iterators5.rs` | 35.7 / **15.0** | 37.5 / **15.7** | 26.9 / **15.1** | 74.5 / **38.3** |

What made the difference (profiles: `perf record -g` attached to the server during the edit loop):

- Diagnostics were cached per top-level item, so an edit in a method of a 1,000-line `impl` or of an inline
  `mod` rechecked the whole impl or module, with all doctests in it. Members of modules, impls, traits and
  extern blocks are now cached one by one.
- `RsUnusedImportInspection` walked the whole module (path resolution and inference of every body) on every
  edit (`PATH_USAGE_KEY` depends on any PSI change): 440 of 510 ms on serde. The usages are now collected
  per item and cached relocatably.
- After a change of the Rust structure (clap's edit is in a `#[cfg_attr(feature = "...")]` of a method)
  every item of the file is checked again (2.2 s). The server now first publishes the diagnostics of the
  edited items merged with the previously published ones of the other items, then the full set.
- Relocating the cached values of the edited file took 17 ms per keystroke on ripgrep: owners are now
  compared on green nodes and the pointers of a value are resolved with a shared path cursor (9 ms).
- The 10 ms grace period of background jobs is 3 ms for the diagnostics of an edited document; the macro
  fingerprint of a file no longer re-checks the attributes of all ancestors of every item.
