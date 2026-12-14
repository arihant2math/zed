#!/usr/bin/env python3
"""Edit-to-diagnostics latency of one position, the way `bench.py run` measures its edit site.

Usage: edit_latency.py [--server rover|ra] --binary PATH PROJECT FILE LINE COL [--edits N]
                       [--max-p50 MS] [--compare FILE LINE COL --max-ratio R]

Waits until the project is loaded, opens FILE (relative to PROJECT), then alternately inserts and
deletes one character at LINE:COL (1-based line, 0-based UTF-16 column; put it inside a string
literal) and waits for the diagnostics of every version (pulled where the server supports it, as
`bench.py run` does). Prints the median and maximum latency and
the number of errors of the last version.

Acceptance checks (exit status 1 on failure): `--max-p50 MS` bounds the median; `--compare` measures a
second position in the same session first (e.g. the same edit outside an attribute macro) and
`--max-ratio R` bounds the median at R times its median plus 5 ms.
"""

import argparse
import json
import os
import statistics
import sys

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "bench"))
from bench import BenchSession  # noqa: E402


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", choices=["rover", "ra"], default="rover")
    ap.add_argument("--binary", required=True)
    ap.add_argument("--log-dir", default="/tmp")
    ap.add_argument("--edits", type=int, default=10)
    ap.add_argument("--init-options", default="{}")
    ap.add_argument("project")
    ap.add_argument("file")
    ap.add_argument("line", type=int)
    ap.add_argument("col", type=int)
    ap.add_argument("--max-p50", type=float)
    ap.add_argument("--compare", nargs=3, metavar=("FILE", "LINE", "COL"))
    ap.add_argument("--max-ratio", type=float, default=2.0)
    args = ap.parse_args()
    project = os.path.realpath(args.project)
    s = BenchSession(args.server, project, args.binary, args.log_dir, "edit_latency")
    s.initialize({"checkOnSave": False} if args.server == "ra" else json.loads(args.init_options))
    s.pump(600, lambda: s.ready_at is not None)

    def measure(rel, line, col):
        path = os.path.realpath(os.path.join(project, rel))
        s.diagnostics_of(path, s.open(path), timeout=120)
        at = {"line": line - 1, "character": col}
        after = {"line": line - 1, "character": col + 1}
        latencies, diags = [], []
        for i in range(args.edits):
            version = s.change(path, at, at, "x") if i % 2 == 0 else s.change(path, at, after, "")
            latency, diags = s.diagnostics_of(path, version, timeout=60, settle=0.3)
            if latency is not None:
                latencies.append(latency * 1000)
        s.close(path)
        if not latencies:
            sys.exit(f"{rel}: no diagnostics arrived")
        errors = sum(1 for d in diags or [] if d.get("severity", 1) == 1)
        p50 = statistics.median(latencies)
        print(f"{rel}:{line}:{col}: p50 {p50:.0f} ms, max {max(latencies):.0f} ms over {len(latencies)} edits, "
              f"{errors} errors", flush=True)
        return p50

    baseline = measure(args.compare[0], int(args.compare[1]), int(args.compare[2])) if args.compare else None
    p50 = measure(args.file, args.line, args.col)
    s.client.shutdown()
    failures = []
    if args.max_p50 is not None and p50 > args.max_p50:
        failures.append(f"p50 {p50:.0f} ms > {args.max_p50:.0f} ms")
    if baseline is not None and p50 > args.max_ratio * baseline + 5:
        failures.append(f"p50 {p50:.0f} ms > {args.max_ratio} x {baseline:.0f} ms + 5 ms")
    if failures:
        print("FAILED:", "; ".join(failures))
        sys.exit(1)


if __name__ == "__main__":
    main()
