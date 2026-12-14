#!/usr/bin/env python3
"""Which files of a directory a server analyzes when the directory is opened as the project root.

Usage: coverage.py --server rover|ra --binary PATH --project DIR --out OUT.json --log-dir DIR
                   [--per-root 3] [--max-files 60] [--init-options JSON]

Every `.rs` file under DIR (outside `target/` and hidden directories) is grouped by its nearest
`Cargo.toml` ("manifest root"; files without one form their own group). Up to `--per-root` files per
group are opened one after another, the way a user browses a repository with several workspaces, and
probed:

- `dependency`: go to definition on the crate name of the first `use` of another crate (not `std`,
  `core`, `alloc`) must land in another file (needs the file's crate and its dependencies);
- `resolve`: go to definition on the first use of a prelude name (`Some`, `Ok`, `Vec`, `String`, ...)
  must land somewhere (needs a crate with a standard library);
- `hover`: hover on the name of the first `fn` must show something;
- rover's `rover/bannerState` (`fileNotInCargoProject`) and the detached-file diagnostics of both servers
  (rover: "not included in module tree", rust-analyzer: `unlinked-file`).

A file counts as analyzed if the first of these probes that has a position in the file succeeds.
Files without either probe position are opened but not counted. The summary lists the manifest roots
none of whose probed files is analyzed.
"""

import argparse
import collections
import json
import os
import random
import re
import sys
import time

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
sys.path.insert(0, os.path.join(HERE, "..", "bench"))
from bench import BenchSession, count_panics  # noqa: E402
from lsp_client import path_to_uri, uri_to_path, utf16_col  # noqa: E402
from qa import hover_text, location_list, mask_source  # noqa: E402

PRELUDE_USE = re.compile(r"(?<![\w:.'#$])(Some|None|Ok|Err|Vec|String|Option|Result|Box)\b(?!\s*!)")
EXTERN_USE = re.compile(r"\buse\s+(?:::)?(?!(?:std|core|alloc|crate|self|super)\b)([A-Za-z_]\w*)\s*::")
FN_DECL = re.compile(r"\bfn\s+(?:r#)?([A-Za-z_]\w*)")
SKIP_DIRS = {"target", "node_modules"}


class CoverageSession(BenchSession):
    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.banners = []

    def handle(self, entry):
        if entry is not None and entry[1].get("method") == "rover/bannerState":
            self.banners = entry[1].get("params", {}).get("banners", [])
        super().handle(entry)


def manifest_root(path, top):
    d = os.path.dirname(path)
    while True:
        if os.path.isfile(os.path.join(d, "Cargo.toml")):
            return os.path.relpath(d, top)
        if d == top or len(d) <= len(top):
            return None
        d = os.path.dirname(d)


def rust_files(top):
    out = []
    for dirpath, dirnames, filenames in os.walk(top):
        dirnames[:] = sorted(d for d in dirnames if d not in SKIP_DIRS and not d.startswith("."))
        out += [os.path.join(dirpath, f) for f in sorted(filenames) if f.endswith(".rs")]
    return out


def pick_files(top, per_root, max_files, rng):
    groups = collections.defaultdict(list)
    for path in rust_files(top):
        groups[manifest_root(path, top)].append(path)
    picked = []
    for root in sorted(groups, key=lambda r: (r is None, r or "")):
        files = groups[root]
        rng.shuffle(files)
        picked += [(root, f) for f in files[:per_root]]
    rng.shuffle(picked)
    picked = sorted(picked[:max_files], key=lambda rf: rf[1])
    return picked, {str(r): len(f) for r, f in groups.items()}


def probe_position(text, regex):
    masked = mask_source(text)
    m = regex.search(masked)
    if not m:
        return None
    line = masked.count("\n", 0, m.start(1))
    line_start = masked.rfind("\n", 0, m.start(1)) + 1
    line_text = text.split("\n")[line]
    return {"line": line, "character": utf16_col(line_text, m.start(1) - line_start + 1)}


def is_detached(d):
    return d.get("code") == "unlinked-file" or "not included in module tree" in d.get("message", "")


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--server", choices=["rover", "ra"], required=True)
    ap.add_argument("--binary", required=True)
    ap.add_argument("--project", required=True)
    ap.add_argument("--out", required=True)
    ap.add_argument("--log-dir", required=True)
    ap.add_argument("--name")
    ap.add_argument("--per-root", type=int, default=3)
    ap.add_argument("--max-files", type=int, default=60)
    ap.add_argument("--init-options", default="{}")
    ap.add_argument("--ready-timeout", type=float, default=600)
    ap.add_argument("--diag-timeout", type=float, default=20)
    args = ap.parse_args()
    top = os.path.realpath(args.project)
    name = args.name or os.path.basename(top)
    os.makedirs(args.log_dir, exist_ok=True)
    picked, group_sizes = pick_files(top, args.per_root, args.max_files, random.Random(0))
    target_dir = os.path.join(os.path.dirname(top), "target-" + name)
    s = CoverageSession(args.server, top, args.binary, args.log_dir, name + ".coverage", target_dir)
    init = {"checkOnSave": False} if args.server == "ra" else json.loads(args.init_options)
    out = {"server": args.server, "project": name, "manifest_roots": group_sizes, "files": []}
    out["initialize_s"] = round(s.initialize(init), 3)
    s.pump(args.ready_timeout, lambda: s.ready_at is not None)
    out["ready_s"] = s.elapsed(s.ready_at) if s.ready_at else None
    s.pump(2)
    for root, path in picked:
        rel = os.path.relpath(path, top)
        version = s.open(path)
        latency, diags = s.diagnostics_of(path, version, timeout=args.diag_timeout)
        s.pump(0.3)
        text = s.texts[path]
        doc = {"uri": path_to_uri(path)}
        rec = {"file": rel, "manifest_root": root, "diag_timeout": latency is None,
               "errors": sum(1 for d in diags or [] if d.get("severity", 1) == 1),
               "detached": any(is_detached(d) for d in diags or []),
               "not_in_project": any(b.get("kind") == "fileNotInCargoProject" and b.get("uri")
                                     and os.path.realpath(uri_to_path(b["uri"])) == path for b in s.banners)}
        pos = probe_position(text, EXTERN_USE)
        if pos:
            _, res, err = s.request("textDocument/definition", {"textDocument": doc, "position": pos}, 15)
            rec["dependency"] = any(loc["path"] != path for loc in location_list(res)) \
                if not err else None
        pos = probe_position(text, PRELUDE_USE)
        if pos:
            _, res, err = s.request("textDocument/definition", {"textDocument": doc, "position": pos}, 15)
            rec["resolve"] = bool(location_list(res)) if not err else None
        pos = probe_position(text, FN_DECL)
        if pos:
            _, res, err = s.request("textDocument/hover", {"textDocument": doc, "position": pos}, 15)
            rec["hover"] = bool(hover_text(res).strip()) if not err else None
        rec["analyzed"] = next((rec[k] for k in ("dependency", "resolve", "hover") if k in rec), None)
        out["files"].append(rec)
        s.close(path)
        print(f"[{name}/{args.server}] {rel}: analyzed={rec['analyzed']} not_in_project={rec['not_in_project']} "
              f"detached={rec['detached']} errors={rec['errors']}", file=sys.stderr, flush=True)
    out["banners_at_end"] = s.banners
    out["crashed"] = s.client.closed
    s.client.shutdown()
    out["panics"] = count_panics(s.stderr_path)
    by_root = collections.defaultdict(lambda: [0, 0])
    probed = [f for f in out["files"] if f["analyzed"] is not None]
    for f in probed:
        by_root[str(f["manifest_root"])][0] += 1
        by_root[str(f["manifest_root"])][1] += bool(f["analyzed"])
    out["roots"] = {r: {"probed": n, "analyzed": a} for r, (n, a) in sorted(by_root.items())}
    out["summary"] = {"opened": len(out["files"]), "probed": len(probed), "analyzed": sum(bool(f["analyzed"]) for f in probed),
                      "not_in_project": sum(f["not_in_project"] for f in out["files"]),
                      "detached": sum(f["detached"] for f in out["files"]),
                      "unanalyzed_roots": sorted(r for r, v in out["roots"].items() if v["analyzed"] == 0)}
    with open(args.out, "w") as f:
        json.dump(out, f, indent=1)
    print(json.dumps(out["summary"]), file=sys.stderr)


if __name__ == "__main__":
    main()
