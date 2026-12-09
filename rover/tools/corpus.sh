#!/usr/bin/env bash
# Runs the intellij-rust test corpus against the Rover engine.
#
# Usage: rover/tools/corpus.sh REPORT [FILTER]
#
# Builds the rover-tests binaries (optimized, with debug assertions), runs all of them with
# ROVER_CORPUS_REPORT=REPORT (one JSON object per test method) and ROVER_CORPUS_FILTER=FILTER
# (a substring of the Kotlin path or class), then prints the outcomes per area.
# ROVER_CORPUS_TIMEOUT, ROVER_CORPUS_JOBS and ROVER_CORPUS_MEMORY_MB are passed through.
set -euo pipefail

if [[ $# -lt 1 ]]; then
    echo "usage: $0 REPORT [FILTER]" >&2
    exit 2
fi

report=$(realpath -m "$1")
filter=${2:-}
rover_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)
binaries=(syntax cargo core ide toml)

profile=(
    --config 'profile.corpus.inherits="dev"'
    --config 'profile.corpus.opt-level=1'
    --config 'profile.corpus.debug="line-tables-only"'
    --config 'profile.corpus.debug-assertions=true'
    --config 'profile.corpus.overflow-checks=true'
    --config 'profile.corpus.incremental=false'
    --config 'profile.corpus.package."*".opt-level=3'
    --profile corpus
)
tests=()
for binary in "${binaries[@]}"; do
    tests+=(--test "$binary")
done

cd "$rover_dir"
cargo test -p rover-tests "${profile[@]}" "${tests[@]}" --no-run

mkdir -p "$(dirname "$report")"
: >"$report"
started=$(date +%s)
for binary in "${binaries[@]}"; do
    ROVER_CORPUS_REPORT="$report" ROVER_CORPUS_FILTER="$filter" \
        cargo test -q -p rover-tests "${profile[@]}" --test "$binary"
done
echo "corpus run took $(($(date +%s) - started))s"

python3 "$rover_dir/tools/corpus_summary.py" "$report"
