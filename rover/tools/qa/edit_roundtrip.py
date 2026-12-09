#!/usr/bin/env python3
"""Deletes a range of a file, waits for diagnostics, restores the text and counts the
"does not exist in the current file version" panics rover-lsp logs afterwards.

Usage: edit_roundtrip.py [--binary PATH] PROJECT FILE LINE COL LEN

LINE and COL are 0-based (UTF-16 columns). With `--no-wait` the restore is sent right after
the deletion, which does not trigger the problem.
"""

import argparse
import os
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from qa import Session  # noqa: E402

STALE = "does not exist in the current file version"


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default="rover-lsp")
    parser.add_argument("--log-dir", default="/tmp")
    parser.add_argument("--no-wait", action="store_true")
    parser.add_argument("project")
    parser.add_argument("file")
    parser.add_argument("line", type=int)
    parser.add_argument("col", type=int)
    parser.add_argument("len", type=int)
    args = parser.parse_args()
    project = os.path.realpath(args.project)
    s = Session("rover", project, args.binary, args.log_dir, "edit-roundtrip")
    s.initialize({})
    s.pump(120, lambda: s.ready_at is not None)
    s.pump(2)
    path = os.path.join(project, args.file)
    with open(path) as f:
        removed = f.read().split("\n")[args.line][args.col : args.col + args.len]
    version = s.open(path)
    s.wait_diagnostics(path, version, 60, 1.0)
    start = {"line": args.line, "character": args.col}
    end = {"line": args.line, "character": args.col + args.len}
    version = s.change(path, start, end, "")
    if not args.no_wait:
        s.wait_diagnostics(path, version, 60, 1.0)
    version = s.change(path, start, start, removed)
    _, diagnostics = s.wait_diagnostics(path, version, 60, 2.0)
    s.client.shutdown()
    with open(s.stderr_path) as f:
        stale = f.read().count(STALE)
    print(f"removed {removed!r}, restored; {len(diagnostics or [])} diagnostics, {stale} stale-node panics")
    print(f"log: {s.stderr_path}")
    sys.exit(1 if stale else 0)


if __name__ == "__main__":
    main()
