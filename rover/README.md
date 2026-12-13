# Rover

Rover is a Rust code intelligence engine: a Rust port of the
[intellij-rust](https://github.com/intellij-rust/intellij-rust) plugin (MIT) and the parts of the
IntelliJ Platform it relies on (Apache-2.0). It provides lexing and parsing into lossless syntax
trees, stubs and indices, incremental name resolution, macro expansion, type inference, MIR-based
analyses, inspections, completion and refactorings, and serves them to editors through the
`rover-lsp` language server. The Zed fork around this directory runs `rover-lsp` as its default Rust
language server, with Rover-specific UI in `crates/rover_ui`.

`rover/` is a standalone Cargo workspace with no GPUI or Zed dependency. All commands below run
from `rover/`.

## Workspace layout

| Crate | Contents |
|---|---|
| `rover-base` | Text primitives, interned ids, VFS, cancellation, bundles, icons, colors, settings, `stdext` |
| `rover-grammar-gen` | Generator for syntax kinds, typed AST, parser and PSI accessors from `RustParser.bnf` |
| `rover-syntax` | Lossless green/red trees, `SyntaxEditor`, Rust and TOML lexers/parsers/AST, doc syntax |
| `rover-cargo` | Cargo workspace model, toolchain discovery, `cargo metadata`, tool runners, manifest editing |
| `rover-db` | `RoverDb` incremental query database, caches, stub and file indices, document edits |
| `rover-core` | PSI, stubs, crate graph, resolve/resolve2, macros, types, DFA/THIR/MIR, import |
| `rover-ide` | Headless IDE features: completion, annotators, inspections, fixes, intentions, refactorings, formatter, runconfig, ... |
| `rover-toml` | `Cargo.toml` completion, resolution, inspections, local crates index, bundled JSON schema |
| `rover-lsp` | The `rover-lsp` server binary (LSP 3.17, rust-analyzer extensions, `rover/*` methods) |
| `rover-test-harness` | `RsTestBase`-style fixtures, markers, golden files and the JSON corpus runner |
| `rover-tests` | The ported intellij-rust test suite (`syntax`, `cargo`, `core`, `ide`, `toml` test binaries) |

The crates form a strict layering
`rover-base → rover-syntax → rover-cargo → rover-db → rover-core → rover-ide → rover-toml → rover-lsp`,
with the test crates on top; see `docs/ARCHITECTURE.md` §2. Some crates keep a `NOTES.md` with
naming and shape decisions that differ from the Kotlin sources.

Every Rust file that ports Kotlin code starts with `//! Ported from intellij-rust: <path>`, one
line per Kotlin file, relative to the intellij-rust repository.

## Everyday commands

```sh
cargo check -p rover-core                               # one crate
cargo clippy --workspace --all-targets -- -D warnings   # must stay warning-free
cargo fmt --all                                         # or `-- --check`
cargo test --workspace --lib                            # unit tests of all crates
cargo test -p rover-ide --lib <filter>                  # targeted unit tests
cargo test -p rover-tests --test core <filter>          # one ported test binary
cargo build -p rover-lsp --release                      # target/release/rover-lsp
```

`rover/clippy.toml` is the workspace Clippy configuration (Zed's root one does not apply here).

`rover-lsp --stdio` speaks JSON-RPC over stdio; `--print-config-schema` prints the JSON schema of
its initialization options. Logs go to stderr, filtered by `ROVER_LOG` (default `info`).

The generated syntax code (`rover-syntax/src/generated/`, `rover-syntax/src/parser/generated_parser.rs`,
`rover-core/src/psi/generated_accessors.rs`) is checked in and was first produced by
`rover-grammar-gen` from intellij-rust's `RustParser.bnf`. It has since been edited by hand for
syntax newer than that grammar (`safe`/`unsafe extern` items, `#[unsafe(..)]` attributes, `use<..>`
precise capturing, ...). Do not regenerate it wholesale: the command below reports those files as
out of date, and rewriting them would drop the newer syntax. Use the generator's output only as a
reference when adding rules.

```sh
cargo run -p rover-grammar-gen -- --check \
    --bnf ~/src/intellij-rust/src/main/grammars/RustParser.bnf \
    --out-ast crates/rover-syntax/src/generated \
    --out-parser crates/rover-syntax/src/parser/generated_parser.rs \
    --out-psi-accessors crates/rover-core/src/psi/generated_accessors.rs
```

## The intellij-rust corpus

`testdata/intellij/` holds the intellij-rust test methods extracted to JSON. The `rover-tests`
binaries run them through `rover-test-harness::json_runner` next to the hand-ported tests.

```sh
bash tools/corpus.sh /tmp/corpus.jsonl                # whole corpus, prints outcomes per area
bash tools/corpus.sh /tmp/corpus.jsonl RsResolveTest  # Kotlin paths/classes containing the filter
python3 tools/corpus_summary.py /tmp/corpus.jsonl --areas --failures 20
```

The report has one JSON object per test method with its outcome (`pass`, `fail`, `panic`,
`timeout`, `unsupported`, `ignored`). `ROVER_CORPUS_TIMEOUT`, `ROVER_CORPUS_JOBS` and
`ROVER_CORPUS_MEMORY_MB` tune the run.

## Real-world QA and benchmarks

Both compare `rover-lsp` against `rust-analyzer` on ripgrep, serde, tokio, clap and rustlings
(cloned into `/tmp/qa` by default).

```sh
tools/bench/scoreboard.sh            # full head-to-head scoreboard
tools/bench/scoreboard.sh --quick    # ripgrep + serde with fewer samples
tools/bench/micro.py edit-diag       # one metric (also semtok, docsym, wsym, refs, inlay, completion, startup, memory)
tools/qa/run_all.sh                  # quality evaluation: completion, goto, hover, false diagnostics
```

Scoreboard results are written to `tools/bench/results/<date>[-quick].{json,md}`; QA results go to
`tools/qa/results/`.

## Prebuilt builds

The `rover_artifacts` workflow (`.github/workflows/rover_artifacts.yml`) builds the Zed fork and
`rover-lsp` in release mode for every push to `rover`, every pull request targeting it, and on manual
dispatch. It also runs `cargo test -p rover-lsp` on Linux. Open the run under the repository's
*Actions* tab and download a package from its *Artifacts* section (kept for 14 days, GitHub login
required), or use `gh run download <run-id> --repo arihant2math/zed`. Each name carries the
built commit:

| Package | Contents |
|---|---|
| `zed-rover-<sha>-linux-x86_64.tar.gz` | `zed-rover.app/bin/zed` (CLI), `libexec/zed-editor`, `libexec/rover-lsp` |
| `zed-rover-<sha>-macos-aarch64.zip` | `Zed Dev.app`, ad-hoc signed, with `rover-lsp` in `Contents/MacOS/` |
| `zed-rover-<sha>-windows-x86_64.zip` | `zed-rover\Zed.exe`, `zed-rover\bin\zed.exe` (CLI), `zed-rover\rover-lsp.exe` |

`rover-lsp` sits next to the editor executable, where the Rover adapter looks for it, so no
configuration is needed. `ROVER_LSP_PATH` or `lsp.rover.binary.path` still take precedence.

```sh
# Linux (built on Ubuntu 24.04: needs glibc 2.39 and Zed's usual runtime libraries)
tar -xzf zed-rover-<sha>-linux-x86_64.tar.gz
zed-rover.app/bin/zed ~/my-crate

# macOS: the app is not notarized, so clear the quarantine flag before the first launch
unzip zed-rover-<sha>-macos-aarch64.zip
xattr -dr com.apple.quarantine "Zed Dev.app"
open "Zed Dev.app"
```

On Windows, extract the zip and run `zed-rover\Zed.exe`; SmartScreen warns about the unsigned
executable (*More info* → *Run anyway*). The builds use the `dev` release channel ("Zed Dev"),
which never auto-updates.

`script/rover-build-artifacts` (Linux, macOS) and `script/rover-build-artifacts.ps1` (Windows)
produce the same packages locally in `target/rover-artifacts/`; run them from the repository root.

## Documentation

| Document | Contents |
|---|---|
| `docs/ARCHITECTURE.md` | Crate boundaries, platform replacements (syntax trees, `RoverDb`, stubs, VFS, concurrency), cross-layer seams, test harness design |
| `docs/CONVENTIONS.md` | Kotlin → Rust translation rules: paths, naming, signatures, idioms |
| `docs/ZED_INTEGRATION.md` | `rover-lsp` in Zed: adapter and settings, remote proxy, LSP and `rover/*` protocol surface, `crates/rover_ui` |
| `docs/QA_REALWORLD.md` | Real-world evaluation against rust-analyzer and the scoreboard |
| `docs/PERF.md` | Profiling method, hotspot analysis and the `P01`–`P10` optimizations |
| `docs/MODERNIZATION.md` | Closing the gap from intellij-rust (2023) to current Rust and RustRover |
| `docs/CLEANUP.md` | Cleanup audit (warnings, dependencies, duplicated helpers, large files) and its tasks |
| `docs/DESIGN_REVIEW.md` | Historical pre-implementation design review; all findings resolved |

`plan/` holds the machine-readable plans (crates, Kotlin-to-Rust mapping and task lists) used to
build Rover.
