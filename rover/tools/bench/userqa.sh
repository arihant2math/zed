#!/usr/bin/env bash
# Scoreboard and file coverage of rover-lsp vs rust-analyzer on the project owner's projects
# (rover/docs/QA_REALWORLD.md, "User projects QA"). The projects are private copies without .git:
# they are copied into the work directory, never modified in place, and nothing from them is
# committed. Projects with a rust-toolchain.toml run with that toolchain (it must be installed:
# rover does not fall back to RUSTUP_TOOLCHAIN when the pinned toolchain is missing).
#
# Usage: rover/tools/bench/userqa.sh [--src ~/userqa/oss] [--workdir DIR] [--lanes 4] [PROJECT...]
#
# Per project: `cargo check --workspace` (default features), `bench.py prepare --ctors 12`, `bench.py run`
# for both servers, then `qa/coverage.py` for both servers. Raw results: WORKDIR/runs, WORKDIR/cov.
# Afterwards: bench/report.py --runs WORKDIR/runs ..., bench/problems.py WORKDIR/runs.
set -euo pipefail

bench_dir=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
rover_dir=$(cd "$bench_dir/../.." && pwd)
src=~/userqa/oss
work=/tmp/$(basename "$(git -C "$rover_dir" rev-parse --show-toplevel)")-userqa
lanes=4
projects=()
while [[ $# -gt 0 ]]; do
    case $1 in
        --src) src=$2; shift ;;
        --workdir) work=$2; shift ;;
        --lanes) lanes=$2; shift ;;
        -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
        *) projects+=("$1") ;;
    esac
    shift
done

declare -A entry=(
    [alacritty]=alacritty/src/main.rs [axum]=axum/src/lib.rs [clap]=src/lib.rs [ext4plus]=src/lib.rs
    [gpuacp]=src/main.rs [graphbot]=graphbot-cli/src/main.rs [libffi-rs]=libffi-rs/src/lib.rs
    [memchr]=src/lib.rs [moonstone]=moonstone-client/src/lib.rs [moss]=src/main.rs [mwbot]=mwbot/src/lib.rs
    [nrf-802154]=nrf-802154/src/lib.rs [nrf70-rs]=nrf70/src/lib.rs [oort_client]=src/lib.rs
    [servo]=components/script/lib.rs [slint]=api/rs/slint/lib.rs [swiss-iroh]=src/main.rs
    [tracing]=tracing/src/lib.rs [typst]=crates/typst/src/lib.rs [virtio-drivers]=src/lib.rs
)
[[ ${#projects[@]} -gt 0 ]] || projects=("${!entry[@]}")

mkdir -p "$work/ws" "$work/runs/logs" "$work/cov"
binary="$work/rover-lsp"
(cd "$rover_dir" && cargo build --release -p rover-lsp)
cp "${CARGO_TARGET_DIR:-$rover_dir/target}/release/rover-lsp" "$binary"
ra=$(RUSTUP_TOOLCHAIN=stable rustup which rust-analyzer)

lane() {
    local name=$1 entry=$2 dir="$work/ws/$1" check_args=
    # moss: `usertest` is a std binary for aarch64 Linux, the rest of the workspace targets aarch64-unknown-none.
    [[ $name != moss ]] || check_args="--exclude usertest"
    export RUSTUP_AUTO_INSTALL=0
    if [[ -f $dir/rust-toolchain.toml || -f $dir/rust-toolchain ]]; then unset RUSTUP_TOOLCHAIN; else export RUSTUP_TOOLCHAIN=stable; fi
    {
        (cd "$dir" && CARGO_TARGET_DIR="$work/ws/target-$name" RUSTC_WRAPPER= cargo check --workspace $check_args \
            --keep-going --message-format short 2>&1 | grep -E '^error|Finished' || true)
        cd "$work/ws"
        [[ -f $work/runs/$name.plan.json ]] || python3 "$bench_dir/bench.py" prepare --project "$name" --name "$name" \
            --entry "$entry" --out "$work/runs/$name.plan.json" --ctors 12
        for server in rover ra; do
            local bin=$([[ $server == rover ]] && echo "$binary" || echo "$ra")
            python3 "$bench_dir/bench.py" run --server $server --binary "$bin" --plan "$work/runs/$name.plan.json" \
                --out "$work/runs/$name.$server.json" --log-dir "$work/runs/logs"
            python3 "$rover_dir/tools/qa/coverage.py" --server $server --binary "$bin" --project "$name" \
                --out "$work/cov/$name.$server.json" --log-dir "$work/runs/logs"
        done
    } > "$work/runs/logs/$name.lane.log" 2>&1
    echo "$name done"
}
export -f lane
export work binary ra bench_dir rover_dir

for name in "${projects[@]}"; do
    [[ -d $work/ws/$name ]] || cp -a "$src/$name" "$work/ws/$name"
done
# Binary assets are missing from the copies; `include_bytes!` needs them to compile.
for f in alacritty/extra/logo/compat/alacritty-term.png servo/components/default-resources/resources/rippy.png \
         servo/components/net/resources/rippy.png; do
    [[ ! -d $work/ws/${f%%/*} || -f $work/ws/$f ]] || python3 -c "import base64,sys; open(sys.argv[1],'wb').write(base64.b64decode(
        'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='))" "$work/ws/$f"
done
[[ ! -d $work/ws/oort_client ]] || mkdir -p "$work/ws/oort_client/target"   # its build script writes target/bundle_output.rs
for name in "${projects[@]}"; do echo "$name ${entry[$name]}"; done | xargs -P "$lanes" -L 1 bash -c 'lane "$@"' _
