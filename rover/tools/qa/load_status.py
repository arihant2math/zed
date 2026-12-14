#!/usr/bin/env python3
"""What a user sees while a server loads a project: its status messages, banners and analysis of one file.

Usage: load_status.py [--server rover|ra] --binary PATH PROJECT [FILE] [--strict]

Prints every `experimental/serverStatus`, `rover/bannerState` and `window/showMessage` notification
until the server is ready, then opens FILE (default `src/lib.rs`) and tries go to definition on its
first prelude name (`Some`, `Ok`, `Vec`, ...). With `--strict` the exit status is 1 if the file is not
analyzed (no definition) while the last status still reports `health: ok`, i.e. the project failed to
load without telling the user.
"""

import argparse
import json
import os
import re
import sys

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lsp_client import path_to_uri, utf16_col  # noqa: E402
from qa import Session, location_list, mask_source  # noqa: E402

PRELUDE = re.compile(r"(?<![\w:.])(Some|None|Ok|Err|Vec|String|Option|Result|Box)\b")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", choices=["rover", "ra"], default="rover")
    ap.add_argument("--binary", required=True)
    ap.add_argument("--log-dir", default="/tmp")
    ap.add_argument("--strict", action="store_true")
    ap.add_argument("project")
    ap.add_argument("file", nargs="?", default="src/lib.rs")
    args = ap.parse_args()
    project = os.path.realpath(args.project)
    s = Session(args.server, project, args.binary, args.log_dir, "load_status")
    s.initialize({"checkOnSave": False} if args.server == "ra" else {})
    s.pump(300, lambda: s.ready_at is not None)
    s.pump(3)
    path = os.path.realpath(os.path.join(project, args.file))
    s.wait_diagnostics(path, s.open(path), 60, 1.0)
    text = s.texts[path]
    m = PRELUDE.search(mask_source(text))
    analyzed = None
    if m:
        line = text.count("\n", 0, m.start(1))
        line_text = text.split("\n")[line]
        col = m.start(1) - (text.rfind("\n", 0, m.start(1)) + 1) + 1
        _, res = s.client.request("textDocument/definition", {"textDocument": {"uri": path_to_uri(path)},
                                  "position": {"line": line, "character": utf16_col(line_text, col)}}, timeout=30)
        analyzed = bool(location_list(res))
    s.pump(1)
    for t, params in s.status:
        print(f"{t:7.2f}s status {json.dumps(params)[:300]}")
    for _, message in s.client.notification_log:
        if message.get("method") in ("rover/bannerState", "window/showMessage"):
            print(f"{message['method']} {json.dumps(message.get('params'))[:300]}")
    s.client.shutdown()
    health = s.status[-1][1].get("health") if s.status else None
    print(f"{args.file}: analyzed={analyzed}, last health={health}")
    if args.strict and analyzed is False and health == "ok":
        print("FAILED: the file is not analyzed but the server reports a healthy, loaded project")
        sys.exit(1)


if __name__ == "__main__":
    main()
