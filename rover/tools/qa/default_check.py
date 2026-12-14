#!/usr/bin/env python3
"""Checks completion of `default` after `::` at real `::default()` call sites.

Usage: default_check.py [--server rover|ra] [--binary PATH] [--max N] [--trigger] [--warmup S] PROJECT

Every sampled `X::default()` site is edited to `X::()` (and, with --prefix, to `X::d()`), completion is
requested after `::`, and the rank of `default` among the returned items (ordered by sortText, then label)
is recorded. Prints a summary and optionally writes the per-site results as JSON (--out).

Rover reports readiness before its first def maps are built; requests in the next seconds can come back
empty or cancelled, so --warmup (seconds) keeps them out of a ranking measurement.
"""

import argparse
import json
import os
import random
import re
import sys
import time

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lsp_client import LspError, LspTimeout, path_to_uri, utf16_col  # noqa: E402
from qa import Session, completion_names  # noqa: E402

SITE = re.compile(r"(?<=[\w>])::default\(\)")
SKIP_DIRS = {"target", ".git", "node_modules"}


def find_sites(project):
    sites = []
    for root, dirs, files in os.walk(project):
        dirs[:] = sorted(d for d in dirs if d not in SKIP_DIRS and not d.startswith("."))
        for name in sorted(files):
            if not name.endswith(".rs"):
                continue
            path = os.path.join(root, name)
            try:
                with open(path, encoding="utf-8") as f:
                    text = f.read()
            except (OSError, UnicodeDecodeError):
                continue
            for m in SITE.finditer(text):
                line_start = text.rfind("\n", 0, m.start()) + 1
                line_text = text[line_start : text.find("\n", m.start()) if "\n" in text[m.start() :] else len(text)]
                if line_text.lstrip().startswith("//"):
                    continue
                sites.append((path, m.start() + 2))
    return sites


def position(text, offset):
    line = text.count("\n", 0, offset)
    line_start = text.rfind("\n", 0, offset) + 1
    line_text = text[line_start : text.find("\n", offset) if "\n" in text[offset:] else len(text)]
    return {"line": line, "character": utf16_col(line_text, offset - line_start)}


def rank_of(items, name, prefix):
    items = [it for it in items if any(n.startswith(prefix) for n in completion_names(it))] if prefix else items
    items.sort(key=lambda it: (it.get("sortText") or it.get("label") or "", it.get("label") or ""))
    for i, it in enumerate(items):
        if name in completion_names(it):
            return i + 1, len(items)
    return None, len(items)


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--server", choices=["rover", "ra"], default="rover")
    parser.add_argument("--binary", default="rover-lsp")
    parser.add_argument("--log-dir", default="/tmp")
    parser.add_argument("--max", type=int, default=40)
    parser.add_argument("--seed", type=int, default=1)
    parser.add_argument("--prefix", default="", help="text typed after `::` before requesting completion")
    parser.add_argument("--trigger", action="store_true", help="send the context of typing `:`, as editors do")
    parser.add_argument("--show", type=int, default=0, help="print the labels of the first N items")
    parser.add_argument("--line", type=int, action="append", default=[], help="only check sites on these lines")
    parser.add_argument("--settle", type=float, default=0, help="seconds to wait after opening a file")
    parser.add_argument("--warmup", type=float, default=2, help="seconds to wait once the server is ready")
    parser.add_argument("--out")
    parser.add_argument("--file", action="append", default=[], help="only check sites in these files (relative paths)")
    parser.add_argument("project")
    args = parser.parse_args()
    project = os.path.realpath(args.project)
    sites = find_sites(project)
    if args.file:
        sites = [it for it in sites if os.path.relpath(it[0], project) in args.file]
    if args.line:
        sites = [it for it in sites if open(it[0], encoding="utf-8").read().count("\n", 0, it[1]) + 1 in args.line]
    random.Random(args.seed).shuffle(sites)
    sites = sorted(sites[: args.max])

    name = os.path.basename(project)
    s = Session(args.server, project, args.binary, args.log_dir, f"default-{name}")
    s.initialize({"checkOnSave": False} if args.server == "ra" else {})
    s.pump(600, lambda: s.ready_at is not None)
    s.pump(args.warmup)
    results = []
    for path, offset in sites:
        with open(path, encoding="utf-8") as f:
            text = f.read()
        s.open(path)
        s.pump(args.settle)
        start = position(text, offset)
        end = position(text, offset + len("default"))
        s.change(path, start, end, args.prefix)
        caret = dict(start, character=start["character"] + len(args.prefix))
        params = {"textDocument": {"uri": path_to_uri(path)}, "position": caret}
        if args.trigger:
            params["context"] = (
                {"triggerKind": 3} if args.prefix else {"triggerKind": 2, "triggerCharacter": ":"}
            )
        rank, count, latency, error = None, 0, None, None
        deadline = time.monotonic() + 60
        while True:
            try:
                latency, res = s.client.request("textDocument/completion", params, timeout=60)
            except (LspError, LspTimeout) as e:
                error = str(e)
                break
            items = res.get("items", []) if isinstance(res, dict) else (res or [])
            rank, count = rank_of(items, "default", args.prefix)
            if args.show:
                top = sorted(items, key=lambda it: (it.get("sortText") or "", it.get("label") or ""))
                print("   ", [it.get("label") for it in top[: args.show]])
            if items or time.monotonic() > deadline or args.server == "rover":
                break
            s.pump(1)
        s.change(path, start, caret, "default")
        s.close(path)
        line = text[text.rfind("\n", 0, offset) + 1 : text.find("\n", offset)].strip()
        results.append(
            {
                "path": os.path.relpath(path, project),
                "line": start["line"] + 1,
                "text": line[:120],
                "rank": rank,
                "items": count,
                "latency_ms": round(latency * 1000) if latency is not None else None,
                "error": error,
            }
        )
        print(f"{os.path.relpath(path, project)}:{start['line'] + 1}: rank={rank} items={count}  {line[:80]}", flush=True)
    s.client.shutdown()

    found = [r for r in results if r["rank"]]
    top = lambda k: sum(1 for r in found if r["rank"] <= k)
    print(
        f"{name} [{args.server}]: sites={len(results)} offered={len(found)} top1={top(1)} top5={top(5)} "
        f"top10={top(10)} missing={len(results) - len(found)}"
    )
    if args.out:
        with open(args.out, "w") as f:
            json.dump(results, f, indent=1)


if __name__ == "__main__":
    main()
