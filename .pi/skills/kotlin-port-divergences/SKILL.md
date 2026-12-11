---
name: kotlin-port-divergences
description: "Recurring ways ported code diverges from intellij-rust where the IntelliJ platform acted implicitly (post-edit reformat, node identity by text range, stub-only AST guard, unregistered services and extension lists, UTF-16 offsets, Kotlin null semantics), with the Rover helpers to use. Use when porting or fixing Kotlin-derived engine code, or when output differs only in whitespace, a fix or highlight is missing, or a stale-node or 'Access to tree elements not allowed' panic appears."
---

# Where ports diverge from intellij-rust

General mapping rules are in `rover/docs/CONVENTIONS.md` (§4 has the platform → Rover table). Read it
for new code. This skill covers what actually broke in ~500 test-fix and QA reports.

## Workflow for a divergence

1. Find the Kotlin original: the `//! Ported from intellij-rust: <path>` header of the Rust file, then
   `~/src/intellij-rust/<path>`. Find the reverse direction with
   `grep -rln 'Ported from intellij-rust: .*/RsFoo.kt' rover/crates`. If nothing matches, check whether the
   file was dropped or deferred by design:
   `jq -c '.[] | select(.kotlin|endswith("/RsFoo.kt")) | {action,reason}' ~/port/plan/units.json`
   (its `rust` paths are planned locations; ~30% don't exist, so trust the headers).
2. Diff the logic branch by branch. Then ask what the *platform* did around the call (reformat,
   whitespace, registration, caching) that the Kotlin never spells out. That is where most bugs were.
3. Fix it in the shared helper or the ported code, not in a test-specific path.

## Divergence classes (reports mentioning each, out of 490 test-fix reports)

**1. No automatic reformat after PSI edits (124).** IntelliJ's `PostprocessReformattingAspect` and
`CodeEditUtil` reformat inserted or replaced PSI and fix whitespace around deletions. Rover's
`SyntaxEditor` + `PsiTransaction` do neither. Symptoms: `let  x` (double space), `let var:i32`,
unindented inserted `use`, a leftover blank line, `/*c*/in foo`. Use the existing helpers in `rover-ide`
instead of writing a new one (the first two are `pub(crate)`; import them from their fix modules):
- `apply_and_reformat(ctx, editor)`: commit and reformat what was inserted
  (`rover/crates/rover-ide/src/fixes/add_remaining_arms_fix.rs`, with `reformat_ranges`, `reformat_edit` and `changed_ranges`);
- `commit_and_reformat_junctions(ctx, editor)`: also reformats where text was deleted
  (`rover/crates/rover-ide/src/fixes/remove_assoc_type_binding_fix.rs`);
- `reformat_editor(editor, range, settings)` for editor-based actions (`rover/crates/rover-ide/src/formatter/code_style_manager.rs`).
Reformat only the changed ranges. Reformatting an empty range at a deletion point re-indented
unrelated code. Spacing inside macro arguments is read-only, so `format_ranges` leaves it alone
by design.

**2. Missing pieces reported as "never ported / never registered / always returned" (48).** Check:
- extension lists `ALL_ANNOTATORS` (`rover-ide/src/annotator.rs`), `ALL_INSPECTIONS`, `ALL_INTENTIONS`,
  `ALL_COMPLETION_PROVIDERS`; order must match `META-INF/rust-core.xml`. `rover-toml` contributors can't go into
  `rover-ide` lists (dependency direction); they are registered by the LSP and the test engine;
- services: `db.try_service::<T>()` returns `None` when nothing registered it, and the feature then
  silently does nothing (the macro expansion manager's `Weak<RoverDb>` was never registered). Services are registered in
  `rover/crates/rover-lsp/src/engine/project.rs` *and* `rover/crates/rover-tests/src/engine/project.rs`.
  A service registered in only one of them works in the corpus but not in Zed, or the other way round;
- platform handlers. Several exist only as test glue in `rover/crates/rover-tests/src/engine/`
  (`typing/selection_quoting.rs`, `tab_out.rs`, `web_references.rs`), so the engine and `rover-lsp` don't have them.
  Engine code that needs one (e.g. completion insert handlers registering tab-out scopes) needs it moved into
  `rover-ide/src/framework/`, and the glue then has to delegate to it. That is a two-scope change; see the
  `rover-corpus` skill on BLOCKED handling.

**3. Node identity is (tree, text range) (16).** `NodeKey` = tree id + pointer. Any edit that shifts text
invalidates handles after it ("`<node>` does not exist in the current file version", `rover-core/src/psi/element.rs`).
Don't hold element handles across your own commits: re-find them in the committed tree (e.g. by
offset from the start of an unchanged ancestor). intellij-rust code that keeps PSI across `replace` needs
this rewrite. The move refactoring still panics on this.

**4. Stub-only guard (13).** `"Access to tree elements not allowed. path=..."` (`rover-db/src/files.rs`) means a
stub-only test parsed a file. Typical causes: state that Kotlin keeps on the PSI object being stored in
syntax-tree root data, `.syntax(db)` on a `PsiNode::Stub` handle, or resolve walking local scopes for an
item nested in a block. Use the generated stub-aware accessors on `PsiNode<T>` (CONVENTIONS §3).

**5. Kotlin semantics lost in translation.**
- `reference.resolve()` returns null when `multiResolve` has more than one result; `singleOrNull()` is not `first()`.
- Kotlin string offsets are UTF-16 units; Rover's `TextSize` is bytes. Convert at LSP or fixture boundaries.
- `check(...)`/`error(...)` throw. Ports turn them into `tracing::error!` + `None`; keep the branch structure the same.
- `hashCode`-dependent behaviour (e.g. the macro-expansion directory layout) differs because Rover uses another hash.
  Testmarks that depend on it will not fire the same way.

**6. Kotlin tables frozen in 2023.** Tool-attribute namespaces (`diagnostic`, `rust_analyzer`), edition 2024,
`expr_2021`, prelude contents, and compiler feature lists caused real-world false errors (RW2, RW3). Check
against current rustc when a list looks closed.

**7. Machine-specific performance traps.** `DashMap::default()` makes 4×cores shards. On this 96-core host
that is 512 shards and ~160 KB per map, which added up to 1.9 GB in per-function caches (RW5). Use
`DashMap::with_capacity_and_hasher_and_shard_amount(..)` for small per-node maps (see `rs_resolve_cache.rs`).
Cache values for throwaway trees (completion copies, expansions) with a bound, because nothing frees them.

## Gotchas

- `RsBundle` messages come from `rover/crates/rover-base/resources/messages/RsBundle.properties`; test
  expectations compare the exact text. Copy keys and wording from intellij-rust, don't paraphrase.
- Code-style options IntelliJ reads from `CodeStyle.getLanguageSettings` live in `CommonCodeStyleSettings` /
  `RsCodeStyleSettings` (`rover-ide/src/framework/formatting.rs`, `rover-ide/src/formatter/`); a hard-coded
  `true` there blocked RsCommenterTest for 7 waves.
- `rover-ide/src/framework/formatting.rs` and `rover-ide/src/formatter/impl_/spacing.rs` are rebase-conflict
  hotspots (14 and 7). Keep edits there small and local.
