# RW6: completion latency and memory

Both servers ran side by side, one project at a time (`qa.py run --server rover --diagnostics`,
`--max-files 200` for tokio and clap, the positions of QA_REALWORLD.md §2). "Before" is
`rover-lsp` of the base commit, "after" the working tree with the RW6 changes; both are release
builds. Binding sites come from a rust-analyzer run of the same positions and are excluded. The
machine was shared with other agents.

- `latency.txt`: `latency.py` output, completion latency per project and category, and RSS.
- `summary-before.json`, `summary-after.json`: `qa.py report` output. Apart from latency and
  memory, all numbers (completion hits and ranks, hover, definitions, diagnostics) are equal.

Where the time went, from `perf` profiles of the QA runs:

- Every `didChange` blocked the main loop, and so the completion request behind it, while the
  cached values of the edited file were moved to the reparsed tree: each moved node was looked
  up from the root, which parsed every function body of the new tree once more (115 ms per
  edit of ripgrep's `flags/defs.rs`). Reparsed files now reuse the parsed bodies of the old
  tree with the same text, and the values are relocated in parallel (37 ms).
- Completion infers the enclosing function on the file copy (65–90% of the slow requests). Name
  resolution asked for the info of the enclosing local scopes for every path again, walking
  up the blocks, collecting their items and looking for the originals of the copy's blocks;
  these infos are now cached per scope.
- The impls of dependencies and the resolve results inside dependencies survive changes of
  workspace files, trait paths for method completion are cached per crate and mod, and impl
  candidates per impl lookup.

Memory: `edit_loop.py` on serde (4 rounds over all positions) levels off (RSS after loading and
each round: before 2199, 3160, 3500, 3623, 3789 MiB; after 2077, 2743, 2959, 3086, 3142 MiB).
