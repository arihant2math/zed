#!/usr/bin/env python3
"""Runs a language server on a small Cargo project and prints what a user would see.

Usage: repro.py [--server rover|ra] [--binary PATH] PROJECT FILE...

Each FILE (relative to PROJECT) is opened and its diagnostics printed. A `$0` marker in a file
is removed before opening; completion, hover and go-to-definition are requested there.
`--at FILE:LINE:COL` (1-based) requests them at a position without editing the file, which
is how private projects are probed. `--quiescent` waits after each open until the server
reports no work for `--settle` seconds, e.g. while it loads a workspace discovered from the
opened file, and `--status` prints every `experimental/serverStatus` message at the end.

With `--strict` the exit status is 1 if a file gets an error-severity diagnostic, its diagnostics do not
arrive within `--diag-timeout` seconds, a request at `$0` fails, an `--expect`ed completion label is
missing, or the server logs a panic: the acceptance check for a reproduction of a false positive,
completion miss, hang or crash.
"""

import argparse
import json
import os
import sys
import time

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
    parser.add_argument("--diag-timeout", "--timeout", type=float, default=60,
                        help="seconds to wait for the diagnostics of a file")
    parser.add_argument("--at", action="append", default=[], metavar="FILE:LINE:COL",
                        help="request completion, hover and goto at this 1-based position")
    parser.add_argument("--settle", type=float, default=1.0)
    parser.add_argument("--quiescent", action="store_true",
                        help="after each open, wait until the server is idle for --settle seconds")
    parser.add_argument("--status", action="store_true", help="print the serverStatus messages")
    parser.add_argument("project")
    parser.add_argument("files", nargs="*")
    args = parser.parse_args()
    project = os.path.realpath(args.project)
    s = Session(args.server, project, args.binary, args.log_dir, "repro")
    s.initialize({"checkOnSave": False} if args.server == "ra" else json.loads(args.init_options))
    s.pump(120, lambda: s.ready_at is not None)
    s.pump(2)
    failures = []
    probes = {}
    for at in args.at:
        rel, line, col = at.rsplit(":", 2)
        probes.setdefault(rel, []).append((int(line) - 1, int(col) - 1))
    texts = {}
    for rel in list(dict.fromkeys(args.files + list(probes))):
        path = os.path.realpath(os.path.join(project, rel))
        with open(path) as f:
            text = f.read()
        caret = text.find("$0")
        text = text.replace("$0", "")
        lines = text.split("\n")
        if caret >= 0:
            line = text.count("\n", 0, caret)
            probes.setdefault(rel, []).insert(0, (line, caret - (text.rfind("\n", 0, caret) + 1)))
        texts[rel] = (path, lines)
        s.versions[path] += 1
        s.client.notify(
            "textDocument/didOpen",
            {"textDocument": {"uri": path_to_uri(path), "languageId": "rust", "version": s.versions[path], "text": text}},
        )
        t0 = time.monotonic()
        latency, _ = s.wait_diagnostics(path, s.versions[path], timeout=args.diag_timeout, settle=args.settle)
        if latency is None:
            failures.append(f"{rel}: no diagnostics within {args.diag_timeout:.0f} s")
        print(f"-- opened {rel}: diagnostics after {time.monotonic() - t0:.1f} s", file=sys.stderr)
        if args.quiescent:
            wait_quiescent(s, args.settle, timeout=600)
    for rel, (path, lines) in texts.items():
        published = [d for _, v, d in s.diagnostics.get(path, []) if v in (s.versions[path], None)]
        diags = published[-1] if published else None
        print(f"== {rel}: {len(diags or [])} diagnostics" + ("" if published else " (none published)"))
        failures.extend(f"{rel}:{d['range']['start']['line'] + 1}: {d['message'].splitlines()[0]}"
                        for d in diags or [] if d.get("severity", 1) == 1)
        for d in diags or []:
            line = d["range"]["start"]["line"]
            print(f"  {line + 1}: [{d.get('severity')}] {d.get('code') or ''} {d['message'].splitlines()[0]}")
            print(f"      {lines[line].strip()}")
        for line, col in probes.get(rel, []):
            failures.extend(f"{rel}: {failure}" for failure in probe(s, args, path, lines, line, col))
    if args.status:
        for t, status in s.status:
            print(f"  status {t:7.1f}s {status.get('health')} quiescent={status.get('quiescent')} {status.get('message')}")
    s.client.shutdown()
    with open(s.stderr_path) as f:
        panics = [l for l in f if "panicked" in l]
    if panics:
        print(f"{len(panics)} panic lines in {s.stderr_path}")
        failures.append(f"{len(panics)} panics")
    if args.strict and failures:
        print(f"FAILED ({len(failures)}):", *failures[:20], sep="\n  ")
        sys.exit(1)


def wait_quiescent(s, settle, timeout):
    """Waits until the last serverStatus is quiescent and no other arrives for `settle` seconds."""
    deadline = time.monotonic() + timeout
    count, quiet_since = len(s.status), time.monotonic()
    while time.monotonic() < deadline:
        s.pump(0.1)
        if len(s.status) != count:
            count, quiet_since = len(s.status), time.monotonic()
        elif (not s.status or s.status[-1][1].get("quiescent")) and time.monotonic() - quiet_since >= settle:
            return True
    return False


def probe(s, args, path, lines, line, col):
    """Requests completion, hover and goto at a position and returns the failures."""
    failures = []
    position = {"line": line, "character": utf16_col(lines[line], col)}
    doc = {"uri": path_to_uri(path)}
    print(f"  @ {line + 1}:{col + 1} {lines[line].strip()[:80]}")
    for method in ("textDocument/completion", "textDocument/hover", "textDocument/definition"):
        params = {"textDocument": doc, "position": position}
        try:
            latency, res = s.client.request(method, params, timeout=30)
        except (LspError, LspTimeout) as e:
            print(f"  {method}: error {e}")
            failures.append(f"{method}: {e}")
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
                    failures.append(f"completion misses {name!r}")
        elif method.endswith("hover"):
            print(f"  hover: {hover_text(res)[:300]!r}")
        else:
            print(f"  definition: {location_list(res)}")
    return failures


if __name__ == "__main__":
    main()
