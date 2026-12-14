#!/usr/bin/env python3
"""Runs a language server on a small Cargo project and prints what a user would see.

Usage: repro.py [--server rover|ra] [--binary PATH] PROJECT FILE...

Each FILE (relative to PROJECT) is opened and its diagnostics printed. A `$0` marker in a file
is removed before opening; completion, hover and go-to-definition are requested there.

With `--strict` the exit status is 1 if a file gets an error-severity diagnostic, its diagnostics do not
arrive within `--diag-timeout` seconds, a request at `$0` fails, an `--expect`ed completion label is
missing, or the server logs a panic: the acceptance check for a reproduction of a false positive,
completion miss, hang or crash.
"""

import argparse
import json
import os
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lsp_client import LspError, LspTimeout, path_to_uri, utf16_col  # noqa: E402
from qa import Session, hover_text, location_list  # noqa: E402


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--server", choices=["rover", "ra"], default="rover")
    parser.add_argument("--binary", default="rover-lsp")
    parser.add_argument("--log-dir", default="/tmp")
    parser.add_argument("--items", type=int, default=15)
    parser.add_argument("--init-options", default="{}", help="JSON initializationOptions for rover")
    parser.add_argument("--expect", action="append", default=[], help="report the rank of this completion label")
    parser.add_argument("--strict", action="store_true", help="exit with 1 on errors, timeouts or panics")
    parser.add_argument("--diag-timeout", type=float, default=60)
    parser.add_argument("project")
    parser.add_argument("files", nargs="+")
    args = parser.parse_args()
    project = os.path.realpath(args.project)
    s = Session(args.server, project, args.binary, args.log_dir, "repro")
    s.initialize({"checkOnSave": False} if args.server == "ra" else json.loads(args.init_options))
    s.pump(120, lambda: s.ready_at is not None)
    s.pump(2)
    failures = []
    for rel in args.files:
        path = os.path.realpath(os.path.join(project, rel))
        with open(path) as f:
            text = f.read()
        caret = text.find("$0")
        text = text.replace("$0", "")
        s.versions[path] += 1
        s.client.notify(
            "textDocument/didOpen",
            {"textDocument": {"uri": path_to_uri(path), "languageId": "rust", "version": s.versions[path], "text": text}},
        )
        latency, diags = s.wait_diagnostics(path, s.versions[path], timeout=args.diag_timeout, settle=1.0)
        lines = text.split("\n")
        if latency is None:
            failures.append(f"{rel}: no diagnostics within {args.diag_timeout:.0f} s")
        failures.extend(f"{rel}:{d['range']['start']['line'] + 1}: {d['message'].splitlines()[0]}"
                        for d in diags or [] if d.get("severity", 1) == 1)
        print(f"== {rel}: {len(diags or [])} diagnostics")
        for d in diags or []:
            line = d["range"]["start"]["line"]
            print(f"  {line + 1}: [{d.get('severity')}] {d.get('code') or ''} {d['message'].splitlines()[0]}")
            print(f"      {lines[line].strip()}")
        if caret < 0:
            continue
        line = text.count("\n", 0, caret)
        col = caret - (text.rfind("\n", 0, caret) + 1)
        position = {"line": line, "character": utf16_col(lines[line], col)}
        doc = {"uri": path_to_uri(path)}
        for method in ("textDocument/completion", "textDocument/hover", "textDocument/definition"):
            params = {"textDocument": doc, "position": position}
            try:
                latency, res = s.client.request(method, params, timeout=30)
            except (LspError, LspTimeout) as e:
                print(f"  {method}: error {e}")
                failures.append(f"{rel}: {method}: {e}")
                continue
            if method.endswith("completion"):
                items = res.get("items", []) if isinstance(res, dict) else (res or [])
                items.sort(key=lambda it: it.get("sortText") or it.get("label"))
                labels = [it.get("label") for it in items]
                print(f"  completion ({latency * 1000:.0f} ms, {len(items)} items): {labels[: args.items]}")
                for name in args.expect:
                    rank = labels.index(name) + 1 if name in labels else None
                    print(f"  expected {name!r}: {f'rank {rank}' if rank else 'missing'}")
                    if rank is None:
                        failures.append(f"{rel}: completion misses {name!r}")
            elif method.endswith("hover"):
                print(f"  hover: {hover_text(res)[:300]!r}")
            else:
                print(f"  definition: {location_list(res)}")
    s.client.shutdown()
    with open(s.stderr_path) as f:
        panics = [l for l in f if "panicked" in l]
    if panics:
        print(f"{len(panics)} panic lines in {s.stderr_path}")
        failures.append(f"{len(panics)} panics")
    if args.strict and failures:
        print(f"FAILED ({len(failures)}):", *failures[:20], sep="\n  ")
        sys.exit(1)


if __name__ == "__main__":
    main()
