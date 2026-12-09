#!/usr/bin/env python3
"""Groups rover's diagnostics on projects that `cargo check` accepts.

Usage: diagnostics.py OUT_DIR [--severity N]

Every error-level diagnostic is a false positive there. Messages are grouped by code and by
the message with backticked names replaced by `_`; each group lists per-project counts,
frequent names and a few example locations.
"""

import argparse
import collections
import json
import os
import re


def normalize(message):
    return re.sub(r"`[^`]*`", "`_`", message.split("\n")[0])


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("out")
    parser.add_argument("--severity", type=int, default=1)
    args = parser.parse_args()
    groups = {}
    totals = collections.Counter()
    for fname in sorted(os.listdir(args.out)):
        if not fname.endswith(".rover.json"):
            continue
        project = fname[: -len(".rover.json")]
        with open(os.path.join(args.out, fname)) as f:
            result = json.load(f)
        root = result.get("project_root") or os.path.join(os.path.dirname(os.path.abspath(args.out)), project)
        for file in result.get("files", []):
            lines = None
            for d in file["diagnostics"] or []:
                if d.get("severity") != args.severity:
                    continue
                totals[project] += 1
                key = (d.get("code") or "", normalize(d["message"]))
                g = groups.setdefault(
                    key,
                    {"code": key[0], "message": key[1], "total": 0, "projects": collections.Counter(),
                     "names": collections.Counter(), "files": set(), "examples": []},
                )
                g["total"] += 1
                g["projects"][project] += 1
                g["files"].add(f"{project}/{file['file']}")
                g["names"].update(re.findall(r"`([^`]*)`", d["message"].split("\n")[0])[:1])
                if len(g["examples"]) < 6 and not any(e.startswith(f"{project}/") for e in g["examples"][-1:]):
                    if lines is None:
                        try:
                            with open(os.path.join(root, file["file"]), encoding="utf-8", errors="replace") as f:
                                lines = f.read().split("\n")
                        except OSError:
                            lines = []
                    line = d["range"]["start"]["line"]
                    text = lines[line].strip() if line < len(lines) else ""
                    g["examples"].append(f"{project}/{file['file']}:{line + 1}: {text[:140]}")
    ordered = sorted(groups.values(), key=lambda g: -g["total"])
    print(
        json.dumps(
            {
                "totals": dict(totals),
                "groups": [
                    {
                        "code": g["code"],
                        "message": g["message"],
                        "total": g["total"],
                        "files": len(g["files"]),
                        "projects": dict(g["projects"]),
                        "top_names": g["names"].most_common(8),
                        "examples": g["examples"],
                    }
                    for g in ordered
                ],
            },
            indent=1,
        )
    )


if __name__ == "__main__":
    main()
