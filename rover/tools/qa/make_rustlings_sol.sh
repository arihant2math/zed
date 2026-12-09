#!/usr/bin/env bash
# Builds a stand-alone Cargo project from the rustlings solutions (beginner-style code that
# compiles; the exercises themselves are broken on purpose).
#
# Usage: make_rustlings_sol.sh RUSTLINGS_CHECKOUT OUT_DIR
set -euo pipefail

src=$(realpath "$1")
out=$(realpath -m "$2")
mkdir -p "$out"
rm -rf "$out/solutions"
cp -r "$src/solutions" "$out/solutions"
cp "$src/Cargo.lock" "$out/Cargo.lock"
{
    echo 'bin = ['
    grep '_sol"' "$src/dev/Cargo.toml" | sed 's#\.\./solutions#solutions#'
    echo ']'
    echo
    echo '[workspace]'
    echo
    echo '[package]'
    echo 'name = "rustlings-sol"'
    echo 'edition = "2024"'
    echo 'publish = false'
    echo
    echo '[dependencies]'
    grep '^tokio' "$src/dev/Cargo.toml"
    echo
    echo '[lints.rust]'
    echo 'dead_code = "allow"'
} >"$out/Cargo.toml"
