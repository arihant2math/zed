#!/usr/bin/env python3
"""Real-world evaluation of rover-lsp (and rust-analyzer as a baseline).

Subcommands:
  sample  PROJECT OUT.json        pick completion/goto/hover positions in a Cargo project
  truth   PROJECT POSITIONS.json  attach grep-based definition ground truth to the positions
  run     --server rover|ra ...   drive a language server over the project, write results JSON
  report  RESULTS_DIR             print the per-project tables used by QA_REALWORLD.md
"""

import argparse
import collections
import json
import os
import random
import re
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
from lsp_client import LspClient, LspError, LspTimeout, path_to_uri, uri_to_path, utf16_col  # noqa: E402

KEYWORDS = set(
    """as async await break const continue crate dyn else enum extern false fn for if impl in let loop
    match mod move mut pub ref return self Self static struct super trait true type unsafe use where
    while union macro_rules yield try gen box abstract become do final macro override priv typeof
    unsized virtual default auto""".split()
)
BINDING_PREFIXES = re.compile(
    r"(?:\blet|\bmut|\bfn|\bfor|\bref|\bstruct|\benum|\bimpl|\btype|\btrait|\bmod|\bconst|\bstatic|\bunion|\bmacro_rules!|'|\bas|\buse|\bcrate|\bwhere|\bdyn)\s*$"
)
IDENT = r"[A-Za-z_][A-Za-z0-9_]*"


# ---------------------------------------------------------------------------------------------
# Source masking: comments and literals become spaces so that regexes only see code.


def mask_source(text):
    out = list(text)
    i, n = 0, len(text)

    def blank(a, b):
        for k in range(a, b):
            if out[k] != "\n":
                out[k] = " "

    while i < n:
        c = text[i]
        if text.startswith("//", i):
            j = text.find("\n", i)
            j = n if j < 0 else j
            blank(i, j)
            i = j
        elif text.startswith("/*", i):
            depth, j = 1, i + 2
            while j < n and depth:
                if text.startswith("/*", j):
                    depth, j = depth + 1, j + 2
                elif text.startswith("*/", j):
                    depth, j = depth - 1, j + 2
                else:
                    j += 1
            blank(i, j)
            i = j
        elif c in "rb" and re.match(r"(?:br|r)#*\"", text[i : i + 260]) and (i == 0 or not (text[i - 1].isalnum() or text[i - 1] == "_")):
            m = re.match(r"(?:br|r)(#*)\"", text[i:])
            close = '"' + m.group(1)
            j = text.find(close, i + m.end())
            j = n if j < 0 else j + len(close)
            blank(i, j)
            i = j
        elif c == '"':
            j = i + 1
            while j < n and text[j] != '"':
                j += 2 if text[j] == "\\" else 1
            blank(i, min(j + 1, n))
            i = j + 1
        elif c == "'":
            m = re.match(r"'(?:\\(?:x[0-9a-fA-F]{2}|u\{[0-9a-fA-F]+\}|.)|[^\\'\n])'", text[i : i + 16])
            if m:
                blank(i, i + m.end())
                i += m.end()
            else:
                i += 1
        else:
            i += 1
    return "".join(out)


# ---------------------------------------------------------------------------------------------
# Project files


def cargo_metadata(project, no_deps):
    argv = ["cargo", "metadata", "--format-version", "1"]
    if no_deps:
        argv.append("--no-deps")
    out = subprocess.run(argv, cwd=project, check=True, capture_output=True, text=True).stdout
    return json.loads(out)


def workspace_files(project):
    """The `.rs` files under the source directories of the workspace targets."""
    meta = cargo_metadata(project, no_deps=True)
    members = set(meta["workspace_members"])
    roots = set()
    for package in meta["packages"]:
        if package["id"] not in members:
            continue
        for target in package["targets"]:
            src = target["src_path"]
            directory = os.path.dirname(src)
            if os.path.basename(src) == "build.rs" and directory == os.path.dirname(package["manifest_path"]):
                roots.add(src)
            else:
                roots.add(directory)
    files = set()
    for root in roots:
        if root.endswith(".rs"):
            files.add(os.path.realpath(root))
            continue
        for dirpath, dirnames, filenames in os.walk(root):
            dirnames[:] = [d for d in dirnames if d != "target" and not d.startswith(".")]
            if any(f.endswith(".stderr") for f in filenames):
                # trybuild compile-fail fixtures
                dirnames[:] = []
                continue
            files.update(os.path.realpath(os.path.join(dirpath, f)) for f in filenames if f.endswith(".rs"))
    return sorted(f for f in files if not needs_nightly(f))


def needs_nightly(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return "#![feature(" in f.read()


# ---------------------------------------------------------------------------------------------
# Position sampling


def candidates_in_file(path, project):
    with open(path, encoding="utf-8", errors="replace") as f:
        text = f.read()
    masked = mask_source(text)
    lines = text.split("\n")
    mlines = masked.split("\n")
    rel = os.path.relpath(path, project)
    out = []
    in_macro_rules = 0
    for lineno, (line, mline) in enumerate(zip(lines, mlines)):
        stripped = mline.strip()
        if "macro_rules!" in mline:
            in_macro_rules = 1
        if in_macro_rules:
            in_macro_rules += mline.count("{") - mline.count("}")
            if in_macro_rules <= 1 and "}" in mline:
                in_macro_rules = 0
            continue
        if "$" in mline or stripped.startswith("#") or not stripped:
            continue
        is_use = re.match(r"(?:pub(?:\([^)]*\))?\s+)?use\b", stripped) is not None
        indent = len(mline) - len(mline.lstrip(" "))
        for m in re.finditer(r"(?<=[\w)\]?])\s*\.\s*(" + IDENT + r")\s*(?:::<[^>]*>)?\s*\(", mline):
            name = m.group(1)
            if name not in KEYWORDS and not name.isdigit():
                out.append(("method", rel, lineno, m.start(1), name, line))
        if not is_use:
            for m in re.finditer(r"::\s*(" + IDENT + r")\b", mline):
                name = m.group(1)
                if name not in KEYWORDS and not mline[m.end(1) :].lstrip().startswith("!"):
                    out.append(("path", rel, lineno, m.start(1), name, line))
        if indent >= 8 and not is_use:
            for m in re.finditer(r"(?<![\w.:'$#])(" + IDENT + r")\b", mline):
                name = m.group(1)
                after = mline[m.end(1) :].lstrip()
                before = mline[: m.start(1)]
                if (
                    name in KEYWORDS
                    or len(name) < 2
                    or after.startswith(("::", "!", ":", "{"))
                    or after.startswith("=") and not after.startswith("==")
                    or BINDING_PREFIXES.search(before)
                    or re.search(r"\|[^|]*$", before)
                ):
                    continue
                out.append(("ident", rel, lineno, m.start(1), name, line))
    return out


def sample(project, per_category, seed):
    rng = random.Random(seed)
    by_category = collections.defaultdict(list)
    for path in workspace_files(project):
        for cand in candidates_in_file(path, project):
            by_category[cand[0]].append(cand)
    positions = []
    for category in ("method", "path", "ident"):
        cands = by_category[category]
        rng.shuffle(cands)
        per_file = collections.Counter()
        picked = []
        for cand in cands:
            if per_file[cand[1]] >= 2:
                continue
            per_file[cand[1]] += 1
            picked.append(cand)
            if len(picked) >= per_category:
                break
        for category, rel, line, col, name, text in picked:
            positions.append(
                {
                    "category": category,
                    "file": rel,
                    "line": line,
                    "col": col,
                    "col16": utf16_col(text, col),
                    "end16": utf16_col(text, col + len(name)),
                    "name": name,
                    "text": text.strip()[:160],
                }
            )
    positions.sort(key=lambda p: (p["file"], p["line"], p["col"]))
    return positions


# ---------------------------------------------------------------------------------------------
# Ground truth for go-to-definition: item definitions with a globally unique name.

DEF_RE = re.compile(
    r"\b(?:fn|struct|enum|union|trait|type|const|static|mod)\s+(?:mut\s+)?(?:r#)?(?!(?:fn|unsafe|extern|async)\b)("
    + IDENT
    + r")|\bmacro_rules!\s*("
    + IDENT
    + r")"
)


def sysroot_library():
    sysroot = subprocess.run(["rustc", "--print", "sysroot"], capture_output=True, text=True, check=True).stdout.strip()
    return os.path.join(sysroot, "lib/rustlib/src/rust/library")


def definition_index(project):
    meta = cargo_metadata(project, no_deps=False)
    roots = {os.path.dirname(p["manifest_path"]) for p in meta["packages"]}
    roots.add(os.path.realpath(project))
    lib = sysroot_library()
    for crate in ("core", "alloc", "std"):
        roots.add(os.path.join(lib, crate))
    index = collections.defaultdict(set)
    seen = set()
    for root in sorted(roots):
        for dirpath, dirnames, filenames in os.walk(root):
            dirnames[:] = [d for d in dirnames if d != "target" and not d.startswith(".")]
            for fname in filenames:
                if not fname.endswith(".rs"):
                    continue
                path = os.path.realpath(os.path.join(dirpath, fname))
                if path in seen:
                    continue
                seen.add(path)
                try:
                    with open(path, encoding="utf-8", errors="replace") as f:
                        masked = mask_source(f.read())
                except OSError:
                    continue
                for lineno, line in enumerate(masked.split("\n")):
                    if "$" in line:
                        continue
                    for m in DEF_RE.finditer(line):
                        index[m.group(1) or m.group(2)].add((path, lineno))
    return index


def attach_truth(project, positions):
    index = definition_index(project)
    for p in positions:
        defs = index.get(p["name"], set())
        p["truth"] = None
        if len(defs) != 1:
            continue
        if p["category"] == "path" and p["name"][0].isupper():
            # Most likely an enum variant, which the index does not see.
            continue
        if p["category"] == "ident":
            path = os.path.join(project, p["file"])
            with open(path, encoding="utf-8", errors="replace") as f:
                text = mask_source(f.read())
            local = re.search(
                r"(?:\blet\s+(?:mut\s+)?|[(,|]\s*(?:mut\s+)?)" + re.escape(p["name"]) + r"\b\s*[:,)|=]", text
            )
            if local:
                continue
        (path, line), = defs
        p["truth"] = {"path": path, "line": line}
    return positions


# ---------------------------------------------------------------------------------------------
# Running a server


class Session:
    def __init__(self, server, project, binary, log_dir, name, target_dir=None):
        self.server = server
        self.project = os.path.realpath(project)
        env = dict(os.environ)
        env["RUST_BACKTRACE"] = "1"
        env["CARGO_TARGET_DIR"] = target_dir or os.path.join(tempfile.gettempdir(), "rover-qa-target-" + name)
        env.pop("RUSTC_WRAPPER", None)
        if server == "rover":
            env.setdefault("ROVER_LOG", "info")
        argv = [binary]
        self.stderr_path = os.path.join(log_dir, f"{name}.{server}.stderr")
        self.t0 = time.monotonic()
        self.client = LspClient(argv, self.project, self.stderr_path, env)
        self.diagnostics = {}
        self.status = []
        self.ready_at = None
        self.saw_busy = False
        self.versions = collections.Counter()
        self.texts = {}

    def elapsed(self, t):
        return round(t - self.t0, 3)

    def handle(self, entry):
        if entry is None:
            return
        t, message = entry
        method = message.get("method")
        params = message.get("params") or {}
        if method == "textDocument/publishDiagnostics":
            path = os.path.realpath(uri_to_path(params["uri"]))
            self.diagnostics.setdefault(path, []).append((t, params.get("version"), params["diagnostics"]))
        elif method == "experimental/serverStatus":
            self.status.append((self.elapsed(t), params))
            if not params.get("quiescent"):
                self.saw_busy = True
            elif self.ready_at is None and self._is_ready_status(params):
                self.ready_at = t

    def _is_ready_status(self, params):
        if self.server == "rover":
            return "Loaded" in (params.get("message") or "") or params.get("health") != "ok"
        return self.saw_busy

    def pump(self, timeout, until=None):
        deadline = time.monotonic() + timeout
        while True:
            if until is not None and until():
                return True
            remaining = deadline - time.monotonic()
            if remaining <= 0 or self.client.closed:
                return until is not None and until()
            self.handle(self.client.next_notification(min(remaining, 0.1)))

    def initialize(self, init_options):
        uri = path_to_uri(self.project)
        caps = {
            "general": {"positionEncodings": ["utf-16"]},
            "window": {"workDoneProgress": True},
            "workspace": {"configuration": True, "workspaceFolders": True},
            "textDocument": {
                "synchronization": {"didSave": True},
                "completion": {
                    "completionItem": {"snippetSupport": True, "labelDetailsSupport": True},
                    "contextSupport": True,
                },
                "hover": {"contentFormat": ["markdown", "plaintext"]},
                "definition": {"linkSupport": True},
                "publishDiagnostics": {"versionSupport": True},
            },
            "experimental": {"serverStatusNotification": True},
        }
        latency, result = self.client.request(
            "initialize",
            {
                "processId": os.getpid(),
                "rootUri": uri,
                "rootPath": self.project,
                "workspaceFolders": [{"uri": uri, "name": os.path.basename(self.project)}],
                "capabilities": caps,
                "initializationOptions": init_options,
            },
            timeout=120,
        )
        self.client.notify("initialized", {})
        return latency

    def open(self, path):
        with open(path, encoding="utf-8", errors="replace") as f:
            text = f.read()
        self.versions[path] += 1
        self.texts[path] = text
        self.client.notify(
            "textDocument/didOpen",
            {"textDocument": {"uri": path_to_uri(path), "languageId": "rust", "version": self.versions[path], "text": text}},
        )
        return self.versions[path]

    def close(self, path):
        self.client.notify("textDocument/didClose", {"textDocument": {"uri": path_to_uri(path)}})

    def change(self, path, start, end, new_text):
        self.versions[path] += 1
        self.client.notify(
            "textDocument/didChange",
            {
                "textDocument": {"uri": path_to_uri(path), "version": self.versions[path]},
                "contentChanges": [{"range": {"start": start, "end": end}, "text": new_text}],
            },
        )
        return self.versions[path]

    def wait_diagnostics(self, path, version, timeout, settle):
        """Waits for diagnostics of `version`, then until none arrive for `settle` seconds."""
        start = time.monotonic()

        def published():
            return any(v == version for _, v, _ in self.diagnostics.get(path, []))

        if not self.pump(timeout, published):
            return None, None
        first = next(t for t, v, _ in self.diagnostics[path] if v == version)
        count = len(self.diagnostics[path])
        quiet_since = time.monotonic()
        while time.monotonic() - start < timeout and time.monotonic() - quiet_since < settle:
            self.pump(0.05)
            if len(self.diagnostics[path]) != count:
                count = len(self.diagnostics[path])
                quiet_since = time.monotonic()
        last = [d for t, v, d in self.diagnostics[path] if v == version or v is None and t >= first]
        return first - start, last[-1] if last else []


def location_list(result):
    if result is None:
        return []
    if isinstance(result, dict):
        result = [result]
    out = []
    for loc in result:
        uri = loc.get("targetUri") or loc.get("uri")
        rng = loc.get("targetSelectionRange") or loc.get("range")
        path = uri_to_path(uri)
        if path.startswith("/"):
            path = os.path.realpath(path)
        out.append({"path": path, "line": rng["start"]["line"]})
    return out


def completion_names(item):
    names = set()
    for key in ("filterText", "label", "insertText"):
        value = item.get(key)
        if value:
            m = re.match(r"(?:r#)?(" + IDENT + ")", value.strip().lstrip("&*").strip())
            if m:
                names.add(m.group(1))
            m = re.match(r"(?:" + IDENT + r"::)+(" + IDENT + ")", value.strip())
            if m:
                names.add(m.group(1))
    edit = item.get("textEdit")
    if edit and edit.get("newText"):
        m = re.match(r"(?:r#)?(" + IDENT + ")", edit["newText"])
        if m:
            names.add(m.group(1))
    return names


def hover_text(result):
    if not result:
        return ""
    contents = result.get("contents")
    if isinstance(contents, dict):
        return contents.get("value", "")
    if isinstance(contents, list):
        return "\n".join(c if isinstance(c, str) else c.get("value", "") for c in contents)
    return contents or ""


def complete(s, doc, position, name, out, prefix, timeout):
    try:
        latency, res = s.client.request(
            "textDocument/completion",
            {"textDocument": doc, "position": position, "context": {"triggerKind": 1}},
            timeout=timeout,
        )
    except LspTimeout:
        out[prefix + "completion_error"] = "timeout"
        return
    except LspError as e:
        out[prefix + "completion_error"] = str(e)[:300]
        return
    items = res.get("items", []) if isinstance(res, dict) else (res or [])
    ordered = sorted(enumerate(items), key=lambda it: (it[1].get("sortText") or it[1].get("label", ""), it[0]))
    rank = next((i for i, (_, item) in enumerate(ordered) if name in completion_names(item)), None)
    out[prefix + "completion_s"] = round(latency, 4)
    out[prefix + "completion_count"] = len(items)
    out[prefix + "completion_bytes"] = len(json.dumps(res))
    out[prefix + "completion_incomplete"] = isinstance(res, dict) and res.get("isIncomplete", False)
    out[prefix + "completion_hit"] = rank is not None
    out[prefix + "completion_rank"] = rank
    out[prefix + "completion_sample"] = [item.get("label") for _, item in ordered[:8]]


def run(args):
    os.makedirs(args.log_dir, exist_ok=True)
    project = os.path.realpath(args.project)
    with open(args.positions) as f:
        positions = json.load(f)
    target_dir = os.path.join(os.path.dirname(project), "target-" + args.name)
    s = Session(args.server, project, args.binary, args.log_dir, args.name, target_dir)
    init_options = {"checkOnSave": False} if args.server == "ra" else json.loads(args.init_options)
    result = {"server": args.server, "project": args.name, "project_root": project, "positions": [], "files": []}
    result["initialize_s"] = round(s.initialize(init_options), 3)

    entry = os.path.realpath(os.path.join(project, args.entry))
    version = s.open(entry)
    s.wait_diagnostics(entry, version, timeout=args.ready_timeout, settle=0)
    first_publish = s.diagnostics.get(entry, [(None,)])[0][0]
    result["first_diagnostics_s"] = s.elapsed(first_publish) if first_publish else None
    s.pump(args.ready_timeout, lambda: s.ready_at is not None)
    result["ready_s"] = s.elapsed(s.ready_at) if s.ready_at else None
    after_ready = [t for t, _, _ in s.diagnostics.get(entry, []) if s.ready_at and t >= s.ready_at]
    if not after_ready and s.ready_at:
        s.pump(60, lambda: any(t >= s.ready_at for t, _, _ in s.diagnostics.get(entry, [])))
        after_ready = [t for t, _, _ in s.diagnostics.get(entry, []) if t >= s.ready_at]
    result["diagnostics_after_ready_s"] = s.elapsed(after_ready[0]) if after_ready else None
    result["rss_at_ready_kb"] = s.client.rss_kb()
    s.pump(args.settle_after_ready)
    s.close(entry)

    if args.diagnostics:
        files = workspace_files(project)
        if args.max_files and len(files) > args.max_files:
            files = sorted(random.Random(1).sample(files, args.max_files))
        for path in files:
            if s.client.closed:
                break
            version = s.open(path)
            latency, diags = s.wait_diagnostics(path, version, timeout=args.diag_timeout, settle=args.diag_settle)
            s.close(path)
            result["files"].append(
                {
                    "file": os.path.relpath(path, project),
                    "latency_s": None if latency is None else round(latency, 3),
                    "diagnostics": diags,
                }
            )

        result["rss_after_diagnostics_kb"] = s.client.rss_kb()

    by_file = collections.defaultdict(list)
    for p in positions:
        by_file[p["file"]].append(p)
    for rel, group in sorted(by_file.items()):
        if s.client.closed:
            break
        path = os.path.realpath(os.path.join(project, rel))
        version = s.open(path)
        s.wait_diagnostics(path, version, timeout=args.diag_timeout, settle=0)
        for p in group:
            if s.client.closed:
                break
            out = {k: p[k] for k in ("category", "file", "line", "col16", "name")}
            out["truth"] = p.get("truth")
            mid = {"line": p["line"], "character": (p["col16"] + p["end16"]) // 2}
            doc = {"uri": path_to_uri(path)}
            for kind, method in (("hover", "textDocument/hover"), ("definition", "textDocument/definition")):
                try:
                    latency, res = s.client.request(method, {"textDocument": doc, "position": mid}, timeout=args.request_timeout)
                    out[kind + "_s"] = round(latency, 4)
                    if kind == "hover":
                        out["hover"] = hover_text(res)[:400]
                    else:
                        out["definition"] = location_list(res)
                except LspTimeout:
                    out[kind + "_error"] = "timeout"
                except LspError as e:
                    out[kind + "_error"] = str(e)[:300]
            start = {"line": p["line"], "character": p["col16"]}
            end = {"line": p["line"], "character": p["end16"]}
            s.change(path, start, end, "")
            complete(s, doc, start, p["name"], out, "", args.request_timeout)
            if not out.get("completion_hit"):
                s.pump(args.retry_delay)
                complete(s, doc, start, p["name"], out, "retry_", args.request_timeout)
            s.change(path, start, start, p["name"])
            s.pump(0)
            result["positions"].append(out)
        s.close(path)
        s.pump(0)

    samples = s.client.rss_samples
    result["rss_timeline_kb"] = samples[:: max(1, len(samples) // 60)]
    result["peak_rss_kb"] = max(s.client.hwm_kb() or 0, s.client.peak_rss_kb)
    result["crashed"] = s.client.closed
    result["status"] = s.status[:20]
    result["exit_code"] = s.client.shutdown()
    result["wall_s"] = round(time.monotonic() - s.t0, 1)
    with open(args.out, "w") as f:
        json.dump(result, f, indent=1)
    print(f"{args.name}/{args.server}: ready {result['ready_s']}s, peak {result['peak_rss_kb'] // 1024} MiB, wall {result['wall_s']}s")


# ---------------------------------------------------------------------------------------------
# Report


def same_location(a, b, slack=0):
    return a["path"] == b["path"] and abs(a["line"] - b["line"]) <= slack


def report(args):
    results = {}
    for fname in sorted(os.listdir(args.results)):
        if fname.endswith(".json") and "." in fname[:-5]:
            name, server = fname[:-5].rsplit(".", 1)
            if server in ("rover", "ra"):
                with open(os.path.join(args.results, fname)) as f:
                    results[(name, server)] = json.load(f)
                positions_path = os.path.join(args.results, f"{name}.positions.json")
                if os.path.exists(positions_path):
                    # The ground truth may have been recomputed after the run.
                    with open(positions_path) as f:
                        truth = {(p["file"], p["line"], p["col16"]): p.get("truth") for p in json.load(f)}
                    for p in results[(name, server)]["positions"]:
                        p["truth"] = truth.get((p["file"], p["line"], p["col16"]), p.get("truth"))
    projects = sorted({n for n, _ in results})
    for server in ("rover", "ra"):
        merged = {"positions": [], "files": [], "peak_rss_kb": 0, "crashed": False}
        for name in projects:
            res = results.get((name, server))
            if not res:
                continue
            root = os.path.dirname(res["project_root"])
            merged["project_root"] = root
            merged["peak_rss_kb"] = max(merged["peak_rss_kb"], res["peak_rss_kb"])
            merged["crashed"] |= res["crashed"]
            merged["positions"] += [dict(p, file=f"{name}/{p['file']}") for p in res["positions"]]
            merged["files"] += [dict(f, file=f"{name}/{f['file']}") for f in res.get("files", [])]
        results[("ALL", server)] = merged
    print(json.dumps(summarize(results, projects + ["ALL"]), indent=1))


def pct(a, b):
    return None if not b else round(100.0 * a / b, 1)


def median(xs):
    xs = sorted(xs)
    return None if not xs else xs[len(xs) // 2]


def p95(xs):
    xs = sorted(xs)
    return None if not xs else xs[min(len(xs) - 1, int(len(xs) * 0.95))]


def binding_sites(res):
    """Positions that rust-analyzer resolves to themselves: new bindings, not completable."""
    if not res:
        return set()
    root = res.get("project_root", "")
    return {
        (p["file"], p["line"], p["col16"])
        for p in res["positions"]
        if any(d["path"] == os.path.join(root, p["file"]) and d["line"] == p["line"] for d in p.get("definition") or [])
    }


def summarize(results, projects):
    summary = {}
    for name in projects:
        entry = {}
        rover = results.get((name, "rover"))
        ra = results.get((name, "ra"))
        bindings = binding_sites(ra)
        entry["binding_sites_excluded_from_completion"] = len(bindings)
        for server, res in (("rover", rover), ("ra", ra)):
            if not res:
                continue
            all_pos = res["positions"]
            pos = [p for p in all_pos if (p["file"], p["line"], p["col16"]) not in bindings]
            comp = [p for p in pos if "completion_s" in p]
            truth = [p for p in all_pos if p.get("truth")]
            row = {
                "initialize_s": res.get("initialize_s"),
                "first_diagnostics_s": res.get("first_diagnostics_s"),
                "ready_s": res.get("ready_s"),
                "diagnostics_after_ready_s": res.get("diagnostics_after_ready_s"),
                "rss_at_ready_mib": (res.get("rss_at_ready_kb") or 0) // 1024,
                "peak_rss_mib": res["peak_rss_kb"] // 1024,
                "crashed": res["crashed"],
                "positions": len(all_pos),
                "completion_positions": len(pos),
                "completion_hit_pct": pct(sum(p["completion_hit"] for p in comp), len(pos)),
                "completion_errors": sum(1 for p in pos if "completion_error" in p),
                "completion_median_ms": None if not comp else round(1000 * median([p["completion_s"] for p in comp])),
                "completion_p95_ms": None if not comp else round(1000 * p95([p["completion_s"] for p in comp])),
                "hover_present_pct": pct(sum(1 for p in all_pos if p.get("hover")), len(all_pos)),
                "hover_unknown_type": sum(1 for p in all_pos if "<unknown>" in p.get("hover", "")),
                "hover_median_ms": round(1000 * (median([p["hover_s"] for p in all_pos if "hover_s" in p]) or 0)),
                "definition_present_pct": pct(sum(1 for p in all_pos if p.get("definition")), len(all_pos)),
                "definition_median_ms": round(1000 * (median([p["definition_s"] for p in all_pos if "definition_s" in p]) or 0)),
                "goto_truth_n": len(truth),
                "goto_truth_correct_pct": pct(
                    sum(1 for p in truth if any(same_location(d, p["truth"], 1) for d in p.get("definition", []))), len(truth)
                ),
                "request_errors": sum(1 for p in all_pos for k in ("hover_error", "definition_error") if k in p),
            }
            errors = collections.Counter(
                "panic" if "panicked" in p["completion_error"] else "cancelled" if "cancelled" in p["completion_error"]
                else p["completion_error"][:40]
                for p in pos if "completion_error" in p
            )
            row["completion_error_kinds"] = dict(errors)
            row["completion_hit_after_retry_pct"] = pct(
                sum(1 for p in pos if p.get("completion_hit") or p.get("retry_completion_hit")), len(pos)
            )
            row["completion_median_items"] = median([p["completion_count"] for p in comp])
            row["completion_median_kib"] = None if not comp else round(median([p["completion_bytes"] for p in comp]) / 1024, 1)
            row["completion_max_kib"] = None if not comp else round(max(p["completion_bytes"] for p in comp) / 1024, 1)
            row["rss_after_diagnostics_mib"] = (res.get("rss_after_diagnostics_kb") or 0) // 1024
            for category in ("method", "path", "ident"):
                cat = [p for p in pos if p["category"] == category]
                row[f"completion_hit_pct_{category}"] = pct(sum(1 for p in cat if p.get("completion_hit")), len(cat))
            if server == "rover" and res.get("files"):
                files = res["files"]
                errors = [d for f in files for d in (f["diagnostics"] or []) if d.get("severity") == 1]
                row["diag_files"] = len(files)
                row["diag_timeouts"] = sum(1 for f in files if f["latency_s"] is None)
                row["diag_median_s"] = median([f["latency_s"] for f in files if f["latency_s"] is not None])
                row["diag_errors"] = len(errors)
                row["diag_files_with_errors"] = sum(
                    1 for f in files if any(d.get("severity") == 1 for d in (f["diagnostics"] or []))
                )
            entry[server] = row
        if rover and ra:
            ra_pos = {(p["file"], p["line"], p["col16"]): p for p in ra["positions"]}
            agree = disagree = ra_only = rover_only = 0
            comp_both = comp_ra_only = comp_rover_only = 0
            for p in rover["positions"]:
                q = ra_pos.get((p["file"], p["line"], p["col16"]))
                if not q:
                    continue
                binding = (p["file"], p["line"], p["col16"]) in bindings
                a, b = p.get("definition") or [], q.get("definition") or []
                if a and b:
                    if any(same_location(x, y) for x in a for y in b):
                        agree += 1
                    else:
                        disagree += 1
                elif b:
                    ra_only += 1
                elif a:
                    rover_only += 1
                if binding:
                    continue
                ch, qh = p.get("completion_hit"), q.get("completion_hit")
                comp_both += bool(ch and qh)
                comp_ra_only += bool(qh and not ch)
                comp_rover_only += bool(ch and not qh)
            entry["vs_ra"] = {
                "goto_agree": agree,
                "goto_disagree": disagree,
                "goto_ra_only": ra_only,
                "goto_rover_only": rover_only,
                "completion_both_hit": comp_both,
                "completion_ra_only_hit": comp_ra_only,
                "completion_rover_only_hit": comp_rover_only,
            }
        summary[name] = entry
    return summary


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("sample")
    p.add_argument("project")
    p.add_argument("out")
    p.add_argument("--per-category", type=int, default=17)
    p.add_argument("--seed", type=int, default=0)
    p = sub.add_parser("truth")
    p.add_argument("project")
    p.add_argument("positions")
    p = sub.add_parser("run")
    p.add_argument("--server", choices=["rover", "ra"], required=True)
    p.add_argument("--binary", required=True)
    p.add_argument("--project", required=True)
    p.add_argument("--name", required=True)
    p.add_argument("--entry", required=True, help="file opened first, relative to the project")
    p.add_argument("--positions", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--log-dir", required=True)
    p.add_argument("--diagnostics", action="store_true")
    p.add_argument("--init-options", default="{}", help="JSON initializationOptions for rover")
    p.add_argument("--max-files", type=int, default=0)
    p.add_argument("--ready-timeout", type=float, default=600)
    p.add_argument("--settle-after-ready", type=float, default=5)
    p.add_argument("--diag-timeout", type=float, default=60)
    p.add_argument("--diag-settle", type=float, default=0.5)
    p.add_argument("--request-timeout", type=float, default=20)
    p.add_argument("--retry-delay", type=float, default=1.0)
    p = sub.add_parser("report")
    p.add_argument("results")
    args = parser.parse_args()
    if args.command == "sample":
        positions = sample(os.path.realpath(args.project), args.per_category, args.seed)
        with open(args.out, "w") as f:
            json.dump(positions, f, indent=1)
        print(f"{len(positions)} positions -> {args.out}")
    elif args.command == "truth":
        with open(args.positions) as f:
            positions = json.load(f)
        attach_truth(os.path.realpath(args.project), positions)
        with open(args.positions, "w") as f:
            json.dump(positions, f, indent=1)
        print(f"{sum(1 for p in positions if p['truth'])}/{len(positions)} positions with unique definitions")
    elif args.command == "run":
        run(args)
    elif args.command == "report":
        report(args)


if __name__ == "__main__":
    main()
