#!/usr/bin/env bash
# Head-to-head scoreboard of rover-lsp and rust-analyzer; see rover/docs/QA_REALWORLD.md (Scoreboard).
#
# Usage: rover/tools/bench/scoreboard.sh [--quick] [--workdir DIR] [--replan] [--no-report] [--all | PROJECT...]
#
# Clones the projects into the work directory (default /tmp/qa, shared with rover/tools/qa), checks
# that they compile, builds rover-lsp in release mode, prepares a sampling plan per project (cached in
# WORKDIR/bench-{full,quick}; --replan recomputes it) and runs both servers one after another on each
# project. Writes rover/tools/bench/results/<date>[-quick].{json,md} unless --no-report is given (the raw
# runs stay in WORKDIR/bench-{full,quick}).
#
# Default projects: ripgrep serde tokio clap rustlings-sol; --quick: ripgrep serde with fewer samples.
# Also known (QA round 4): axum diesel regex rayon nushell helix; --all: all eleven.
set -euo pipefail

bench_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
rover_dir=$(cd "$bench_dir/../.." && pwd)
qa_dir="$rover_dir/tools/qa"
work=/tmp/qa
quick=
replan=
report=1
projects=()
while [[ $# -gt 0 ]]; do
    case $1 in
        --quick) quick=1 ;;
        --replan) replan=1 ;;
        --no-report) report= ;;
        --all) projects+=(ripgrep serde tokio clap rustlings-sol axum diesel regex rayon nushell helix) ;;
        --workdir) work=$2; shift ;;
        -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
        *) projects+=("$1") ;;
    esac
    shift
done
work=$(realpath -m "$work")
if [[ ${#projects[@]} -eq 0 ]]; then
    if [[ -n $quick ]]; then projects=(ripgrep serde); else projects=(ripgrep serde tokio clap rustlings-sol); fi
fi
mode=$([[ -n $quick ]] && echo quick || echo full)
runs="$work/bench-$mode"
logs="$runs/logs"
mkdir -p "$logs" "$bench_dir/results"

declare -A repo=(
    [ripgrep]=BurntSushi/ripgrep
    [serde]=serde-rs/serde
    [tokio]=tokio-rs/tokio
    [rustlings]=rust-lang/rustlings
    [clap]=clap-rs/clap
    [axum]=tokio-rs/axum
    [diesel]=diesel-rs/diesel
    [regex]=rust-lang/regex
    [rayon]=rayon-rs/rayon
    [nushell]=nushell/nushell
    [helix]=helix-editor/helix
)
declare -A commit=(
    [ripgrep]=3e85c6c [serde]=0233d41 [tokio]=b1ad429 [rustlings]=e636ebe [clap]=275db34
    [axum]=ad697e7a04 [diesel]=951e705cfb [regex]=fde4946d4a [rayon]=599425d4a4 [nushell]=61c81b13d2 [helix]=ffcec2edeb
)
# diesel's test targets need exactly one database backend, which a workspace-wide check cannot select.
declare -A check_args=([diesel]="--lib --bins --examples")
declare -A entry=(
    [ripgrep]=crates/core/main.rs
    [serde]=serde/src/lib.rs
    [tokio]=tokio/src/lib.rs
    [rustlings]=src/main.rs
    [rustlings-sol]=solutions/00_intro/intro1.rs
    [clap]=src/lib.rs
    [axum]=axum/src/lib.rs
    [diesel]=diesel/src/lib.rs
    [regex]=src/lib.rs
    [rayon]=src/lib.rs
    [nushell]=src/main.rs
    [helix]=helix-term/src/main.rs
)

cd "$work"
for name in "${projects[@]}"; do
    source_name=${name%-sol}
    if [[ ! -d $source_name ]]; then
        git clone -q --filter=blob:none "https://github.com/${repo[$source_name]}" "$source_name"
        git -C "$source_name" checkout -q "${commit[$source_name]}"
    fi
    if [[ $name == rustlings-sol && ! -d rustlings-sol ]]; then
        "$qa_dir/make_rustlings_sol.sh" "$work/rustlings" "$work/rustlings-sol"
    fi
    echo "== cargo check $name"
    (cd "$name" && CARGO_TARGET_DIR="$work/target-$name" RUSTC_WRAPPER= cargo check --workspace ${check_args[$name]:---all-targets} \
        --keep-going --message-format short 2>&1 | grep -E '^error|Finished' || true)
    if [[ $name == diesel ]]; then
        (cd diesel && CARGO_TARGET_DIR="$work/target-diesel" RUSTC_WRAPPER= cargo check -p diesel --all-targets \
            --features sqlite --message-format short 2>&1 | grep -E '^error|Finished' || true)
    fi
done

echo "== building rover-lsp (release)"
if ! (cd "$rover_dir" && cargo build --release -p rover-lsp >"$logs/build.log" 2>&1); then
    tail -40 "$logs/build.log"
    exit 1
fi
rover="$work/rover-lsp-bench"
cp "${CARGO_TARGET_DIR:-$rover_dir/target}/release/rover-lsp" "$rover"
ra=$(rustup which rust-analyzer)

for name in "${projects[@]}"; do
    plan="$runs/$name.plan.json"
    if [[ -n $replan || ! -f $plan ]]; then
        echo "== planning $name"
        python3 "$bench_dir/bench.py" prepare --project "$name" --name "$name" --entry "${entry[$name]}" \
            --out "$plan" ${quick:+--quick}
    fi
    for server in rover ra; do
        binary=$([[ $server == rover ]] && echo "$rover" || echo "$ra")
        python3 "$bench_dir/bench.py" run --server "$server" --binary "$binary" --plan "$plan" \
            --out "$runs/$name.$server.json" --log-dir "$logs"
    done
done

[[ -n $report ]] || exit 0
date=$(date +%F)
stem="$bench_dir/results/$date$([[ -n $quick ]] && echo -quick || true)"
python3 - "$runs/meta.json" "$mode" "$rover_dir" "$ra" "${projects[@]}" <<'EOF'
import json, os, subprocess, sys
out, mode, rover_dir, ra, *projects = sys.argv[1:]
run = lambda *argv: subprocess.run(argv, capture_output=True, text=True).stdout.strip()
commit = run("git", "-C", rover_dir, "rev-parse", "--short=10", "HEAD")
dirty = run("git", "-C", rover_dir, "status", "--porcelain", "--", "crates")
meta = {
    "date": run("date", "+%F"),
    "mode": mode,
    "projects": projects,
    "rover_commit": commit + ("+dirty" if dirty else ""),
    "ra_version": run(ra, "--version"),
    "rustc_version": run("rustc", "--version"),
    "project_commits": {p: run("git", "-C", p.removesuffix("-sol"), "rev-parse", "--short", "HEAD") for p in projects},
    "machine": f"{os.cpu_count()} CPUs, load average {os.getloadavg()[0]:.1f} at the end",
}
json.dump(meta, open(out, "w"), indent=1)
EOF
python3 "$bench_dir/report.py" --runs "$runs" --meta "$runs/meta.json" --json "$stem.json" --markdown "$stem.md"
