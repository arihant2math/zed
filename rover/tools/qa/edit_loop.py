#!/usr/bin/env python3
"""Measures memory growth and completion latency of a server under repeated edits.

Usage: edit_loop.py [--server rover|ra] --binary PATH --project DIR --positions FILE
                    [--categories ident,path,method] [--rounds N] [--keep N]

Waits until the project is loaded, then for every sampled position (see `qa.py sample`) of the
`--categories`: opens its file, deletes the identifier but its first `--keep` characters,
requests completion there, restores the identifier and closes the file; all of it `--rounds`
times. Prints the RSS after loading and after every round, and the completion latency, item
count and payload size.
"""

import argparse
import json
import os
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lsp_client import LspError, LspTimeout, path_to_uri  # noqa: E402
from qa import Session, complete, p95, median  # noqa: E402


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--server", choices=["rover", "ra"], default="rover")
    parser.add_argument("--binary", required=True)
    parser.add_argument("--project", required=True)
    parser.add_argument("--positions", required=True)
    parser.add_argument("--categories", default="ident,path,method")
    parser.add_argument("--rounds", type=int, default=3)
    parser.add_argument("--keep", type=int, default=0, help="characters of the identifier left typed")
    parser.add_argument("--log-dir", default="/tmp")
    parser.add_argument("--out")
    args = parser.parse_args()
    project = os.path.realpath(args.project)
    with open(args.positions) as f:
        positions = [p for p in json.load(f) if p["category"] in args.categories.split(",")]
    name = os.path.basename(project)
    s = Session(args.server, project, args.binary, args.log_dir, name + "-edit-loop",
                os.path.join(os.path.dirname(project), "target-" + name))
    s.initialize({"checkOnSave": False} if args.server == "ra" else {})
    s.pump(600, lambda: s.ready_at is not None)
    s.pump(5)
    rss = [s.client.rss_kb() // 1024]
    print(f"ready: {rss[0]} MiB", flush=True)
    results = []
    for round_ in range(args.rounds):
        for p in positions:
            path = os.path.realpath(os.path.join(project, p["file"]))
            doc = {"uri": path_to_uri(path)}
            version = s.open(path)
            s.wait_diagnostics(path, version, timeout=60, settle=0)
            keep = min(args.keep, p["end16"] - p["col16"])
            start = {"line": p["line"], "character": p["col16"] + keep}
            end = {"line": p["line"], "character": p["end16"]}
            s.change(path, start, end, "")
            out = {"round": round_, "category": p["category"], "name": p["name"]}
            caret = {"line": p["line"], "character": p["col16"] + keep}
            complete(s, doc, caret, p["name"], out, "", 30)
            s.change(path, start, start, p["name"][keep:])
            s.pump(0)
            s.close(path)
            results.append(out)
        s.pump(1)
        rss.append(s.client.rss_kb() // 1024)
        print(f"round {round_}: {rss[-1]} MiB", flush=True)
    peak = max(s.client.hwm_kb() or 0, s.client.peak_rss_kb) // 1024
    s.client.shutdown()
    ok = [r for r in results if "completion_s" in r]
    lat = [r["completion_s"] for r in ok]
    summary = {
        "rss_mib": rss,
        "peak_rss_mib": peak,
        "completions": len(results),
        "errors": len(results) - len(ok),
        "hits": sum(r["completion_hit"] for r in ok),
        "median_ms": round(1000 * (median(lat) or 0)),
        "p95_ms": round(1000 * (p95(lat) or 0)),
        "max_items": max((r["completion_count"] for r in ok), default=0),
        "max_kib": max((r["completion_bytes"] for r in ok), default=0) // 1024,
    }
    print(json.dumps(summary))
    if args.out:
        with open(args.out, "w") as f:
            json.dump({"summary": summary, "results": results}, f, indent=1)


if __name__ == "__main__":
    main()
