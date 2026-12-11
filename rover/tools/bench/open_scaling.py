#!/usr/bin/env python3
"""Latency after an edit as a function of the number of open files.

Usage: open_scaling.py --server rover|ra --binary PATH --plan PLAN.json [--counts 1,5,10,20,40] [--edits 5]

For each count N a fresh server opens the first N files of the plan (the edit-site file first), waits
for their diagnostics, then `--edits` times inserts a character at the plan's edit site and measures
the latency of a hover requested right after the edit and the time until the diagnostics of the
edited version arrive (then deletes the character again). Prints one line per N.
"""

import argparse
import json
import os
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from bench import BenchSession, percentile  # noqa: E402
from lsp_client import path_to_uri  # noqa: E402


def measure(args, plan, count):
    project = plan["project"]
    site = plan["edit_site"]
    edited = os.path.realpath(os.path.join(project, site["file"]))
    files = [edited] + [os.path.realpath(os.path.join(project, f)) for f in plan["open_files"] if f != site["file"]]
    s = BenchSession(args.server, project, args.binary, args.log_dir, plan["name"] + ".scaling",
                     os.path.join(os.path.dirname(project), "target-" + plan["name"]))
    s.initialize({"checkOnSave": False} if args.server == "ra" else {})
    s.pump(600, lambda: s.ready_at is not None)
    for path in files[:count]:
        s.diagnostics_of(path, s.open(path))
    s.pump(2)
    doc = {"uri": path_to_uri(edited)}
    at = {"line": site["line"], "character": site["col16"]}
    after = {"line": site["line"], "character": site["col16"] + 1}
    hover, diagnostics = [], []
    for _ in range(args.edits):
        start = time.monotonic()
        version = s.change(edited, at, at, "x")
        latency, _, error = s.request("textDocument/hover", {"textDocument": doc, "position": at}, 60)
        if error is None:
            hover.append(latency * 1000)
        _, diags = s.diagnostics_of(edited, version)
        if diags is not None:
            diagnostics.append((time.monotonic() - start) * 1000)
        s.diagnostics_of(edited, s.change(edited, at, after, ""))
    rss = s.rss_kb() // 1024
    s.client.shutdown()
    return hover, diagnostics, rss


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--server", choices=["rover", "ra"], required=True)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--plan", required=True)
    parser.add_argument("--counts", default="1,5,10,20,40")
    parser.add_argument("--edits", type=int, default=5)
    parser.add_argument("--log-dir", default="/tmp")
    args = parser.parse_args()
    with open(args.plan) as f:
        plan = json.load(f)
    print(f"{plan['name']}/{args.server}: edit site {plan['edit_site']['file']}:{plan['edit_site']['line'] + 1}")
    print(f"{'open':>4} {'hover p50':>10} {'hover max':>10} {'diag p50':>10} {'diag max':>10} {'RSS MiB':>8}")
    for count in [int(c) for c in args.counts.split(",")]:
        hover, diagnostics, rss = measure(args, plan, min(count, len(plan["open_files"])))
        cells = [percentile(hover, 0.5), max(hover, default=None), percentile(diagnostics, 0.5), max(diagnostics, default=None)]
        print(f"{count:4} " + " ".join("         –" if c is None else f"{c:10.0f}" for c in cells) + f" {rss:8}", flush=True)


if __name__ == "__main__":
    main()
