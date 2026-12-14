#!/usr/bin/env python3
"""Deletes an identifier and requests completion at its start right away, like typing in an editor, and
reports whether the server answered or cancelled the request.

Usage: complete_after_edit.py [--server rover|ra] [--binary PATH] [--repeat N] PROJECT FILE LINE COL LEN

LINE and COL are 0-based (UTF-16 columns). The file is opened after the project is loaded and its
diagnostics are awaited first; the identifier is restored after each attempt.
"""

import argparse
import os
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lsp_client import LspError, LspTimeout, path_to_uri  # noqa: E402
from qa import Session  # noqa: E402


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--server", choices=["rover", "ra"], default="rover")
    parser.add_argument("--binary", default="rover-lsp")
    parser.add_argument("--log-dir", default="/tmp")
    parser.add_argument("--repeat", type=int, default=3)
    parser.add_argument("project")
    parser.add_argument("file")
    parser.add_argument("line", type=int)
    parser.add_argument("col", type=int)
    parser.add_argument("len", type=int)
    args = parser.parse_args()
    project = os.path.realpath(args.project)
    path = os.path.realpath(os.path.join(project, args.file))
    s = Session(args.server, project, args.binary, args.log_dir, "complete-after-edit")
    s.initialize({"checkOnSave": False} if args.server == "ra" else {})
    s.pump(600, lambda: s.ready_at is not None)
    version = s.open(path)
    s.wait_diagnostics(path, version, 60, 1.0)
    name = s.texts[path].split("\n")[args.line][args.col:args.col + args.len]
    start = {"line": args.line, "character": args.col}
    end = {"line": args.line, "character": args.col + args.len}
    cancelled = 0
    for _ in range(args.repeat):
        s.change(path, start, end, "")
        try:
            latency, result = s.client.request(
                "textDocument/completion",
                {"textDocument": {"uri": path_to_uri(path)}, "position": start, "context": {"triggerKind": 1}},
                timeout=30,
            )
            items = result.get("items", result) if isinstance(result, dict) else result or []
            print(f"completion of `{name}`: {len(items)} items in {latency * 1000:.0f} ms")
        except (LspError, LspTimeout) as e:
            cancelled += 1
            print(f"completion of `{name}`: error: {str(e)[:120]}")
        version = s.change(path, start, start, name)
        s.wait_diagnostics(path, version, 60, 0.5)
    s.client.shutdown()
    print(f"{cancelled} of {args.repeat} requests failed")


if __name__ == "__main__":
    main()
