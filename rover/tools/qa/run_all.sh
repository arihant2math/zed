#!/usr/bin/env bash
# Real-world evaluation of rover-lsp against rust-analyzer; see rover/docs/QA_REALWORLD.md.
#
# Usage: rover/tools/qa/run_all.sh [WORKDIR] [PROJECT...]
#
# Clones the evaluation projects into WORKDIR (default /tmp/qa), checks that they compile,
# builds rover-lsp in release mode, samples positions, runs both servers over each project
# one after another (so that latencies are not skewed by each other) and writes
# WORKDIR/out/summary.json and WORKDIR/out/diagnostics.json.
set -euo pipefail

qa_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
rover_dir=$(cd "$qa_dir/../.." && pwd)
work=$(realpath -m "${1:-/tmp/qa}")
shift || true
projects=("$@")
if [[ ${#projects[@]} -eq 0 ]]; then
    projects=(ripgrep serde tokio rustlings rustlings-sol clap)
fi

declare -A repo=(
    [ripgrep]=BurntSushi/ripgrep
    [serde]=serde-rs/serde
    [tokio]=tokio-rs/tokio
    [rustlings]=rust-lang/rustlings
    [clap]=clap-rs/clap
)
declare -A entry=(
    [ripgrep]=crates/core/main.rs
    [serde]=serde/src/lib.rs
    [tokio]=tokio/src/lib.rs
    [rustlings]=src/main.rs
    [rustlings-sol]=solutions/00_intro/intro1.rs
    [clap]=src/lib.rs
)
declare -A max_files=([tokio]=200 [clap]=200)

mkdir -p "$work/out/logs"
cd "$work"
for name in "${!repo[@]}"; do
    [[ -d $name ]] || git clone -q --depth 1 "https://github.com/${repo[$name]}" "$name"
done
"$qa_dir/make_rustlings_sol.sh" "$work/rustlings" "$work/rustlings-sol"

for name in "${projects[@]}"; do
    echo "== cargo check $name"
    (cd "$name" && CARGO_TARGET_DIR="$work/target-$name" cargo check --workspace --all-targets \
        --message-format short 2>&1 | grep -E '^error|Finished' || true)
done

(cd "$rover_dir" && cargo build --release -p rover-lsp)
cp "${CARGO_TARGET_DIR:-$rover_dir/target}/release/rover-lsp" "$work/rover-lsp"
ra=$(rustup which rust-analyzer)

for name in "${projects[@]}"; do
    out="$work/out/$name"
    python3 "$qa_dir/qa.py" sample "$name" "$out.positions.json"
    python3 "$qa_dir/qa.py" truth "$name" "$out.positions.json"
    common=(--project "$name" --name "$name" --entry "${entry[$name]}"
        --positions "$out.positions.json" --log-dir "$work/out/logs")
    python3 "$qa_dir/qa.py" run --server rover --binary "$work/rover-lsp" "${common[@]}" \
        --out "$out.rover.json" --diagnostics --max-files "${max_files[$name]:-0}"
    python3 "$qa_dir/qa.py" run --server ra --binary "$ra" "${common[@]}" --out "$out.ra.json"
done

python3 "$qa_dir/qa.py" report "$work/out" >"$work/out/summary.json"
python3 "$qa_dir/diagnostics.py" "$work/out" >"$work/out/diagnostics.json"
python3 "$qa_dir/panics.py" "$work/out/logs" >"$work/out/panics.txt"
echo "results in $work/out"
