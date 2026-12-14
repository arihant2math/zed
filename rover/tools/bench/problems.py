#!/usr/bin/env python3
"""Lists every problem found by `bench.py run` in a runs directory, for clustering by root cause.

Usage: problems.py RUNS_DIR [--server rover] [--json OUT]

Per project and server: false errors on compiling files (file:line, code, message), requests slower
than 1 s, request errors and timeouts, diagnostics timeouts, panics and crashes. Ends with the false
errors grouped by message (names in backticks replaced by `_`), the way `qa/diagnostics.py` does.
"""

import argparse
import collections
import glob
import json
import os
import re


def norm(message):
    return re.sub(r"`[^`]*`", "`_`", message.split("\n")[0])


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("runs")
    ap.add_argument("--server", default="rover")
    ap.add_argument("--json")
    args = ap.parse_args()
    groups = collections.defaultdict(list)
    report = {}
    for path in sorted(glob.glob(os.path.join(args.runs, f"*.{args.server}.json"))):
        run = json.load(open(path))
        name = run["project"]
        errors = [(f["file"], line + 1, code, msg) for f in run.get("precision", []) for line, code, msg in f["examples"]]
        timeouts = [f["file"] for f in run.get("precision", []) if f.get("timeout")]
        entry = {
            "false_errors": sum(f["errors"] for f in run.get("precision", [])),
            "files_with_errors": sum(1 for f in run.get("precision", []) if f["errors"]),
            "precision_files": len(run.get("precision", [])),
            "slow": sorted(run.get("slow", []), key=lambda s: -s["ms"]),
            "error_details": run.get("error_details", []),
            "errors": run.get("errors", {}),
            "precision_timeouts": timeouts,
            "panics": run.get("panics"),
            "crashed": run.get("crashed"),
        }
        report[name] = entry
        print(f"== {name}: {entry['false_errors']} false errors in {entry['files_with_errors']}/{entry['precision_files']} files, "
              f"{len(entry['slow'])} requests > 1 s, request errors {entry['errors']}, panics {entry['panics']}, "
              f"crashed {entry['crashed']}")
        for file, line, code, msg in errors:
            print(f"  E {file}:{line} [{code}] {msg.splitlines()[0][:140]}")
            groups[(code, norm(msg))].append(f"{name}:{file}:{line}")
        for s in entry["slow"]:
            print(f"  S {s['kind']} {s['at']} {s['ms']} ms")
        for e in entry["error_details"]:
            print(f"  R {e['kind']} {e['at']}: {e['error'][:100]}")
        for t in timeouts:
            print(f"  T diagnostics timeout {t}")
    print("== false errors by message")
    for (code, msg), where in sorted(groups.items(), key=lambda kv: -len(kv[1])):
        print(f"{len(where):5} [{code}] {msg[:110]}  e.g. {', '.join(where[:3])}")
    if args.json:
        with open(args.json, "w") as f:
            json.dump({"projects": report, "groups": [{"code": c, "message": m, "count": len(w), "where": w}
                                                      for (c, m), w in sorted(groups.items(), key=lambda kv: -len(kv[1]))]},
                      f, indent=1)


if __name__ == "__main__":
    main()
