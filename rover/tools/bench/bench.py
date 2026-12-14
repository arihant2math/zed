#!/usr/bin/env python3
"""Head-to-head benchmark of rover-lsp and rust-analyzer (see rover/tools/bench/scoreboard.sh).

Subcommands:
  prepare --project DIR --name NAME --entry FILE --out PLAN.json [--quick] [--ctors N]
      sample positions, reference targets, workspace-symbol queries, the precision file set, the
      edit site and seeded errors (each validated with `cargo check`) for one project
  run --server rover|ra --binary PATH --plan PLAN.json --out OUT.json --log-dir DIR
      drive one server over one project and record raw measurements
"""

import argparse
import collections
import json
import os
import random
import re
import subprocess
import sys
import threading
import time

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(HERE, "..", "qa"))
from lsp_client import LspError, LspTimeout, path_to_uri, uri_to_path, utf16_col  # noqa: E402
from qa import (  # noqa: E402
    DEF_RE,
    candidates_in_file,
    IDENT,
    Session,
    attach_truth,
    cargo_metadata,
    completion_names,
    definition_index,
    hover_text,
    location_list,
    mask_source,
    sample,
    workspace_files,
)

TRANSIENT_TOOLS = ("cargo", "rustc", "rustup", "rustdoc", "build-script", "cc", "ld", "sh", "git", "curl", "clippy")
TYPE_KEYWORDS = {"struct", "enum", "trait", "union", "type"}


# ---------------------------------------------------------------------------------------------
# Process tree accounting (the server plus its long-lived helpers such as a proc-macro server).


def _proc_stat(pid):
    try:
        with open(f"/proc/{pid}/stat") as f:
            data = f.read()
    except OSError:
        return None
    comm = data[data.index("(") + 1 : data.rindex(")")]
    fields = data[data.rindex(")") + 2 :].split()
    return {"comm": comm, "ppid": int(fields[1]), "cpu_ticks": sum(int(x) for x in fields[11:15])}


def process_tree(root):
    stats = {}
    for name in os.listdir("/proc"):
        if name.isdigit():
            st = _proc_stat(int(name))
            if st:
                stats[int(name)] = st
    children = collections.defaultdict(list)
    for pid, st in stats.items():
        children[st["ppid"]].append(pid)
    tree, todo = [], [root]
    while todo:
        pid = todo.pop()
        if pid in stats:
            tree.append((pid, stats[pid]))
            todo.extend(children[pid])
    return tree


def _rss_kb(pid):
    try:
        with open(f"/proc/{pid}/status") as f:
            for line in f:
                if line.startswith("VmRSS:"):
                    return int(line.split()[1])
    except OSError:
        pass
    return 0


def tree_cpu_s(root):
    """User+system CPU of the server, its live descendants and all children it has reaped."""
    ticks = os.sysconf("SC_CLK_TCK")
    return round(sum(st["cpu_ticks"] for _, st in process_tree(root)) / ticks, 2)


def tree_rss_kb(root):
    return sum(
        _rss_kb(pid)
        for pid, st in process_tree(root)
        if pid == root or not st["comm"].startswith(TRANSIENT_TOOLS)
    )


# ---------------------------------------------------------------------------------------------
# Plan


def compiled_files(project, target_dir):
    """Source files that `cargo check` compiled into the target directory (from its dep-info files)."""
    files = set()
    for dirpath, _, filenames in os.walk(target_dir):
        for fname in filenames:
            if not fname.endswith(".d"):
                continue
            with open(os.path.join(dirpath, fname), encoding="utf-8", errors="replace") as f:
                first = f.readline()
            _, _, deps = first.partition(": ")
            for dep in deps.split():
                if dep.endswith(".rs"):
                    files.add(os.path.realpath(os.path.join(project, dep)))
    return files


def lib_and_bin_dirs(project):
    meta = cargo_metadata(project, no_deps=True)
    members = set(meta["workspace_members"])
    dirs = set()
    for package in meta["packages"]:
        if package["id"] in members:
            for target in package["targets"]:
                if set(target["kind"]) & {"lib", "bin", "proc-macro", "rlib"}:
                    dirs.add(os.path.realpath(os.path.dirname(target["src_path"])))
    return dirs


def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read()


def workspace_definitions(project, files):
    """Item definitions in workspace files: (name, keyword, path, line, col16)."""
    out = []
    for path in files:
        text = read(path)
        lines = text.split("\n")
        for lineno, line in enumerate(mask_source(text).split("\n")):
            if "$" in line:
                continue
            for m in DEF_RE.finditer(line):
                name = m.group(1) or m.group(2)
                keyword = m.group(0).split()[0].rstrip("!")
                col = m.start(1) if m.group(1) else m.start(2)
                out.append((name, keyword, path, lineno, utf16_col(lines[lineno], col)))
    return out


def word_counts(files, names):
    wanted = set(names)
    counts = collections.Counter()
    for path in files:
        for m in re.finditer(r"(?:r#)?\b(" + IDENT + r")\b", mask_source(read(path))):
            if m.group(1) in wanted:
                counts[m.group(1)] += 1
    return counts


def pick_reference_targets(project, files, index, n_refs, n_wsym, rng):
    defs = [d for d in workspace_definitions(project, files) if len(d[0]) >= 4 and len(index.get(d[0], ())) == 1]
    rng.shuffle(defs)
    counts = word_counts(files, [d[0] for d in defs])
    refs, wsym, seen_files = [], [], collections.Counter()
    for name, keyword, path, line, col16 in defs:
        if keyword == "mod" or counts[name] > 300 or seen_files[path] >= 2:
            continue
        rel = os.path.relpath(path, project)
        if len(refs) < n_refs:
            seen_files[path] += 1
            refs.append({"name": name, "kind": keyword, "file": rel, "line": line, "col16": col16, "grep_count": counts[name]})
        elif keyword in TYPE_KEYWORDS and len(wsym) < n_wsym:
            wsym.append({"name": name, "kind": keyword, "file": rel, "line": line})
        if len(refs) >= n_refs and len(wsym) >= n_wsym:
            break
    return refs, wsym


SEEDS = [
    ("type_mismatch", "E0308", 'let _seed: u32 = "seed";'),
    ("unresolved_name", "E0425", "let _seed = seed_undefined_value;"),
    ("wrong_arg_count", "E0061", "core::mem::drop(1u8, 2u8);"),
    ("missing_field", "E0063", "let _seed = core::ops::Range::<u32> { start: 0 };"),
    ("borrow_error", "E0502", "let mut seed_v = [0u32; 2]; let seed_r = &seed_v; seed_v.fill(1); let _seed = seed_r.len();"),
]
FN_LINE = re.compile(
    r"^(\s*)(?:pub(?:\([^)]*\))?\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+\"\s*\"\s+)?fn\s+\w+[^;]*\{\s*$"
)


def seed_candidates(project, files):
    out = []
    for path in files:
        for lineno, line in enumerate(mask_source(read(path)).split("\n")):
            m = FN_LINE.match(line)
            if m and "$" not in line and "const " not in line:
                out.append((path, lineno, m.group(1)))
    return out


def cargo_errors(project, target_dir):
    env = dict(os.environ, CARGO_TARGET_DIR=target_dir)
    env.pop("RUSTC_WRAPPER", None)
    proc = subprocess.run(
        ["cargo", "check", "--workspace", "--all-targets", "--keep-going", "--message-format", "json"],
        cwd=project, env=env, capture_output=True, text=True,
    )
    errors = []
    for line in proc.stdout.splitlines():
        try:
            msg = json.loads(line)
        except ValueError:
            continue
        if msg.get("reason") != "compiler-message" or msg["message"]["level"] != "error":
            continue
        code = (msg["message"].get("code") or {}).get("code")
        for span in msg["message"]["spans"]:
            if span["is_primary"]:
                path = os.path.realpath(os.path.join(project, span["file_name"]))
                errors.append(
                    {"code": code, "path": path, "line": span["line_start"] - 1,
                     "col": span["column_start"] - 1, "end_line": span["line_end"] - 1, "end_col": span["column_end"] - 1}
                )
    return errors


def pick_seeds(project, target_dir, files, per_kind, rng, log):
    candidates = seed_candidates(project, files)
    rng.shuffle(candidates)
    used_files, seeds = set(), []
    pos = 0
    for kind, code, stmt in SEEDS:
        found = attempts = 0
        while found < per_kind and attempts < 8 and pos < len(candidates):
            path, line, indent = candidates[pos]
            pos += 1
            if path in used_files:
                continue
            attempts += 1
            original = read(path)
            lines = original.split("\n")
            prefix = indent + "    "
            new_lines = lines[: line + 1] + [prefix + stmt] + lines[line + 1 :]
            with open(path, "w", encoding="utf-8") as f:
                f.write("\n".join(new_lines))
            try:
                errors = cargo_errors(project, target_dir)
            finally:
                with open(path, "w", encoding="utf-8") as f:
                    f.write(original)
            hits = [e for e in errors if e["path"] == path and e["line"] == line + 1 and e["code"] == code]
            rel = os.path.relpath(path, project)
            log(f"  seed {kind} {rel}:{line + 2}: {'ok' if hits else 'not reported by rustc, skipped'}")
            if not hits:
                continue
            used_files.add(path)
            found += 1
            span = hits[0]
            seeds.append(
                {
                    "kind": kind,
                    "code": code,
                    "file": rel,
                    "after_line": line,
                    "after_col16": utf16_col(lines[line], len(lines[line])),
                    "text": "\n" + prefix + stmt,
                    "stmt_start16": len(prefix),
                    "stmt_end16": len(prefix) + len(stmt),
                    "rustc_span": [span["col"], span["end_col"] if span["end_line"] == span["line"] else len(prefix) + len(stmt)],
                }
            )
    return seeds


def pick_edit_site(project, files):
    def is_src(path):
        rel = os.path.relpath(path, project)
        return not re.search(r"(^|/)(tests|benches|examples)/", rel)

    by_size = sorted((f for f in files if is_src(f)), key=lambda f: -read(f).count("\n"))
    for path in by_size[:10]:
        text = read(path)
        lines, masked = text.split("\n"), mask_source(text).split("\n")
        n = len(lines)
        for lineno in list(range(n // 3, n)) + list(range(0, n // 3)):
            line, mline = lines[lineno], masked[lineno]
            if len(mline) - len(mline.lstrip(" ")) < 8 or "$" in mline or "//" in line.split('"')[0]:
                continue
            for m in re.finditer(r'"', line):
                i = m.start()
                if mline[i] == " " and i + 1 < len(line) and line[i + 1].isalpha() and (i == 0 or line[i - 1] not in "r#b\\"):
                    return {"file": os.path.relpath(path, project), "line": lineno, "col16": utf16_col(line, i + 1),
                            "lines": n, "text": line.strip()[:120]}
    return None


CTOR_NAMES = {"default", "new"}


def sample_ctors(project, files, taken, count, rng):
    """`Type::default` / `Type::new` path positions (category `ctor`), at most two per file."""
    cands = [c for path in files for c in candidates_in_file(path, project)
             if c[0] == "path" and c[4] in CTOR_NAMES and (c[1], c[2], c[3]) not in taken]
    rng.shuffle(cands)
    per_file = collections.Counter()
    out = []
    for _, rel, line, col, name, text in cands:
        if len(out) >= count:
            break
        if per_file[rel] >= 2:
            continue
        per_file[rel] += 1
        out.append({"category": "ctor", "file": rel, "line": line, "col": col, "col16": utf16_col(text, col),
                    "end16": utf16_col(text, col + len(name)), "name": name, "text": text.strip()[:160]})
    return out


def prepare(args):
    project = os.path.realpath(args.project)
    rng = random.Random(0)
    log = lambda msg: print(msg, file=sys.stderr, flush=True)  # noqa: E731
    files = workspace_files(project)
    per_category = 5 if args.quick else 17
    positions = sample(project, per_category, 0)
    if args.ctors:
        taken = {(p["file"], p["line"], p["col"]) for p in positions}
        positions += sample_ctors(project, files, taken, args.ctors, random.Random(2))
        positions.sort(key=lambda p: (p["file"], p["line"], p["col"]))
    attach_truth(project, positions)
    index = definition_index(project)
    refs, wsym = pick_reference_targets(project, files, index, 6 if args.quick else 15, 5 if args.quick else 10, rng)
    target_dir = args.target_dir or os.path.join(os.path.dirname(project), "target-" + args.name)
    built = compiled_files(project, target_dir)
    compiled = [f for f in files if f in built]
    src_dirs = lib_and_bin_dirs(project)
    seed_files = [f for f in compiled if any(f.startswith(d + os.sep) for d in src_dirs)]
    seeds = pick_seeds(project, target_dir, seed_files, 1 if args.quick else 2, random.Random(0), log)
    edit_site = pick_edit_site(project, compiled)
    cap = 30 if args.quick else 150
    precision = compiled if len(compiled) <= cap else sorted(random.Random(1).sample(compiled, cap))
    open_files = sorted(
        {p["file"] for p in positions}
        | {r["file"] for r in refs}
        | {s["file"] for s in seeds}
        | ({edit_site["file"]} if edit_site else set())
    )
    plan = {
        "name": args.name,
        "project": project,
        "entry": args.entry,
        "quick": args.quick,
        "positions": positions,
        "refs": refs,
        "wsym": wsym,
        "seeds": seeds,
        "edit_site": edit_site,
        "edits": 200,
        "edit_samples": 5 if args.quick else 20,
        "per_file_requests": 10 if args.quick else 40,
        "open_files": open_files,
        "precision_files": [os.path.relpath(f, project) for f in precision],
        "precision_lines": sum(read(f).count("\n") + 1 for f in precision),
    }
    with open(args.out, "w") as f:
        json.dump(plan, f, indent=1)
    log(f"{args.name}: {len(positions)} positions, {len(refs)} reference targets, {len(wsym)} symbol queries, "
        f"{len(seeds)} seeded errors, {len(open_files)} open files, {len(precision)} of {len(compiled)} compiled files "
        f"for precision ({len(files)} workspace files)")


# ---------------------------------------------------------------------------------------------
# Running a server


class BenchSession(Session):
    """A `qa.Session` with Zed-like client capabilities and pull diagnostics where supported."""

    def __init__(self, *args, **kwargs):
        super().__init__(*args, **kwargs)
        self.pull = False
        self.extra_workspace_caps = {}
        self.tree_peak_kb = 0
        self.tree_samples = []
        self.sampler = threading.Thread(target=self._sample_tree, daemon=True)
        self.sampler.start()

    def _sample_tree(self):
        pid = self.client.proc.pid
        while not self.client.closed and self.client.proc.poll() is None:
            rss = tree_rss_kb(pid)
            if rss:
                self.tree_peak_kb = max(self.tree_peak_kb, rss)
                self.tree_samples.append((round(time.monotonic() - self.t0, 2), rss))
            time.sleep(0.25)

    def rss_kb(self):
        return tree_rss_kb(self.client.proc.pid)

    def cpu_s(self):
        return tree_cpu_s(self.client.proc.pid)

    def initialize(self, init_options):
        uri = path_to_uri(self.project)
        caps = {
            "general": {"positionEncodings": ["utf-16"]},
            "window": {"workDoneProgress": True},
            "workspace": {
                "configuration": True,
                "workspaceFolders": True,
                "symbol": {"dynamicRegistration": True},
                "inlayHint": {"refreshSupport": True},
                "semanticTokens": {"refreshSupport": True},
                "diagnostics": {"refreshSupport": True},
                **self.extra_workspace_caps,
            },
            "textDocument": {
                "synchronization": {"didSave": True},
                "completion": {
                    "completionItem": {"snippetSupport": True, "labelDetailsSupport": True,
                                       "resolveSupport": {"properties": ["documentation", "detail", "additionalTextEdits"]}},
                    "contextSupport": True,
                },
                "hover": {"contentFormat": ["markdown", "plaintext"]},
                "definition": {"linkSupport": True},
                "signatureHelp": {"signatureInformation": {"parameterInformation": {"labelOffsetSupport": True},
                                                           "activeParameterSupport": True}},
                "documentSymbol": {"hierarchicalDocumentSymbolSupport": True},
                "semanticTokens": {
                    "requests": {"range": True, "full": {"delta": False}},
                    "tokenTypes": [], "tokenModifiers": [], "formats": ["relative"],
                    "multilineTokenSupport": False, "overlappingTokenSupport": False,
                },
                "inlayHint": {"dynamicRegistration": False},
                "publishDiagnostics": {"versionSupport": True, "relatedInformation": True},
                "diagnostic": {"dynamicRegistration": True, "relatedDocumentSupport": True},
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
        self.pull = bool(result["capabilities"].get("diagnosticProvider"))
        self.client.notify("initialized", {})
        return latency

    def request(self, method, params, timeout):
        """(latency, result, error): errors and timeouts are returned, not raised."""
        try:
            latency, result = self.client.request(method, params, timeout=timeout)
            return latency, result, None
        except LspTimeout:
            return None, None, "timeout"
        except LspError as e:
            return None, None, str(e)[:200]

    def diagnostics_of(self, path, version, timeout=60, settle=0.5):
        """Diagnostics of `version` of an open document, the way Zed gets them: pulled from servers that
        support `textDocument/diagnostic`, otherwise pushed. Returns (latency s from now, diagnostics)."""
        start = time.monotonic()
        if self.pull:
            deadline = start + timeout
            while time.monotonic() < deadline and not self.client.closed:
                _, result, error = self.request("textDocument/diagnostic", {"textDocument": {"uri": path_to_uri(path)}},
                                                timeout=deadline - time.monotonic())
                if error is None and result is not None:
                    self.pump(0)
                    return time.monotonic() - start, result.get("items", [])
                if error == "timeout":
                    break
                self.pump(0.05)
            return None, None
        return self.wait_diagnostics(path, version, timeout, settle)


def count_panics(stderr_path):
    """Panics logged by the server (caught per request or inspection, or fatal)."""
    try:
        with open(stderr_path, encoding="utf-8", errors="replace") as f:
            return sum(1 for line in f if re.match(r"thread '[^']*' (\(\d+\) )?panicked at ", line))
    except OSError:
        return None


def percentile(xs, q):
    xs = sorted(xs)
    return None if not xs else xs[min(len(xs) - 1, int(len(xs) * q))]


def full_range(text):
    lines = text.split("\n")
    return {"start": {"line": 0, "character": 0},
            "end": {"line": len(lines) - 1, "character": utf16_col(lines[-1], len(lines[-1]))}}


def has_type(hover):
    return "```" in hover and not any(u in hover for u in ("{unknown}", "<unknown>"))


def completion_rank(result, name, prefix):
    """Rank (0-based) of `name` among the items a client shows for `prefix`, ordered by sortText."""
    items = result.get("items", []) if isinstance(result, dict) else (result or [])
    prefix = prefix.lower()
    shown = []
    for i, item in enumerate(items):
        key = (item.get("filterText") or item.get("label") or "").strip().lstrip("&*.").lower()
        key = key[2:] if key.startswith("r#") else key
        if key.startswith(prefix):
            shown.append((item.get("sortText") or item.get("label") or "", i, item))
    shown.sort(key=lambda x: (x[0], x[1]))
    rank = next((r for r, (_, _, item) in enumerate(shown) if name in completion_names(item)), None)
    return rank, len(items), len(shown)


SLOW_REQUEST_S = 1.0


def request_site(project, params):
    """`file:line:col` (or the query) a request was made at, for the slow-request and error lists."""
    uri = (params.get("textDocument") or {}).get("uri")
    if not uri:
        return params.get("query")
    where = os.path.relpath(uri_to_path(uri), project)
    pos = params.get("position")
    return f"{where}:{pos['line'] + 1}:{pos['character'] + 1}" if pos else where


def run(args):
    with open(args.plan) as f:
        plan = json.load(f)
    project = plan["project"]
    name = plan["name"]
    os.makedirs(args.log_dir, exist_ok=True)
    target_dir = os.path.join(os.path.dirname(project), "target-" + name)
    s = BenchSession(args.server, project, args.binary, args.log_dir, name + ".bench", target_dir)
    init_options = {"checkOnSave": False} if args.server == "ra" else json.loads(args.init_options)
    out = {"server": args.server, "project": name, "pull_diagnostics": None, "lat": collections.defaultdict(list),
           "errors": collections.Counter(), "slow": [], "error_details": []}
    log = lambda msg: print(f"[{name}/{args.server} {time.monotonic() - s.t0:6.1f}s] {msg}", file=sys.stderr, flush=True)  # noqa: E731
    lat, errors = out["lat"], out["errors"]

    def timed(kind, method, params, timeout=None):
        latency, result, error = s.request(method, params, timeout or args.request_timeout)
        where = request_site(project, params)
        if error:
            errors[kind] += 1
            out["error_details"].append({"kind": kind, "at": where, "error": error})
            return None, error
        lat[kind].append(round(latency * 1000, 2))
        if latency > SLOW_REQUEST_S:
            out["slow"].append({"kind": kind, "at": where, "ms": round(latency * 1000)})
        return result, None

    def abspath(rel):
        return os.path.realpath(os.path.join(project, rel))

    tabs = collections.OrderedDict()

    def tab(rel):
        """Makes `rel` the most recent of at most `--tabs` open documents (closing the oldest), like
        switching to it in an editor. Returns the diagnostics after opening, None if it was open."""
        path = abspath(rel)
        if path in tabs:
            tabs.move_to_end(path)
            return path, None
        while len(tabs) >= args.tabs:
            s.close(tabs.popitem(last=False)[0])
        tabs[path] = True
        return path, s.diagnostics_of(path, s.open(path), timeout=args.diag_timeout)

    # Startup.
    out["initialize_s"] = round(s.initialize(init_options), 3)
    out["pull_diagnostics"] = s.pull
    entry = abspath(plan["entry"])
    version = s.open(entry)
    if s.pull:
        s.request("textDocument/diagnostic", {"textDocument": {"uri": path_to_uri(entry)}}, timeout=args.ready_timeout)
        first = min([t for t, _, _ in s.diagnostics.get(entry, [])] + [time.monotonic()])
    else:
        s.pump(args.ready_timeout, lambda: entry in s.diagnostics)
        first = s.diagnostics[entry][0][0] if entry in s.diagnostics else None
    out["first_diagnostics_s"] = s.elapsed(first) if first else None
    s.pump(args.ready_timeout, lambda: s.ready_at is not None)
    out["cpu_until_ready_s"] = s.cpu_s()
    out["ready_s"] = s.elapsed(s.ready_at) if s.ready_at else None
    out["rss_at_ready_kb"] = s.rss_kb()
    if s.pull:
        latency, _ = s.diagnostics_of(entry, version)
        out["ready_diagnostics_s"] = None if latency is None else s.elapsed(time.monotonic())
    else:
        s.pump(120, lambda: s.ready_at and any(t >= s.ready_at for t, _, _ in s.diagnostics.get(entry, [])))
        after = [t for t, _, _ in s.diagnostics.get(entry, []) if s.ready_at and t >= s.ready_at]
        out["ready_diagnostics_s"] = s.elapsed(after[0]) if after else None
    out["cpu_until_ready_diagnostics_s"] = s.cpu_s()
    log(f"ready {out['ready_s']}s, diagnostics {out['ready_diagnostics_s']}s, cpu {out['cpu_until_ready_s']}s")
    s.close(entry)
    s.pump(1)

    # Open all sampled files, then keep only the most recent `--tabs` of them open for the rest.
    open_files = [abspath(rel) for rel in plan["open_files"]]
    for path in open_files:
        latency, _ = s.diagnostics_of(path, s.open(path), timeout=args.diag_timeout)
        if latency is None:
            errors["open_diagnostics"] += 1
            out["error_details"].append({"kind": "open_diagnostics", "at": os.path.relpath(path, project), "error": "timeout"})
        elif latency > SLOW_REQUEST_S:
            out["slow"].append({"kind": "open_diagnostics", "at": os.path.relpath(path, project), "ms": round(latency * 1000)})
    s.pump(3)
    out["steady_rss_kb"] = s.rss_kb()
    log(f"opened {len(open_files)} files, rss {out['steady_rss_kb'] // 1024} MiB")
    for path in open_files:
        s.close(path)
    s.pump(1)

    # Per-file requests.
    for rel in plan["open_files"][: plan["per_file_requests"]]:
        path, _ = tab(rel)
        doc = {"textDocument": {"uri": path_to_uri(path)}}
        timed("document_symbol", "textDocument/documentSymbol", doc)
        timed("semantic_tokens", "textDocument/semanticTokens/full", doc)
        timed("inlay_hints", "textDocument/inlayHint", dict(doc, range=full_range(s.texts[path])))

    # Positions in an idle server: hover, definition, signature help.
    out["positions"] = []
    for p in plan["positions"]:
        path, _ = tab(p["file"])
        doc = {"uri": path_to_uri(path)}
        rec = {k: p[k] for k in ("category", "file", "line", "col16", "name")}
        rec["truth"] = p.get("truth")
        mid = {"line": p["line"], "character": (p["col16"] + p["end16"]) // 2}
        res, err = timed("hover", "textDocument/hover", {"textDocument": doc, "position": mid})
        rec["hover"] = hover_text(res)[:300] if not err else None
        res, err = timed("definition", "textDocument/definition", {"textDocument": doc, "position": mid})
        rec["definition"] = location_list(res) if not err else None
        line_text = s.texts[path].split("\n")[p["line"]]
        if p["category"] == "method":
            paren = line_text.find("(", p["col16"] + len(p["name"]))
            if paren >= 0:
                position = {"line": p["line"], "character": utf16_col(line_text, paren + 1)}
                res, err = timed("signature_help", "textDocument/signatureHelp",
                                 {"textDocument": doc, "position": position, "context": {"triggerKind": 1, "isRetrigger": False}})
                rec["signature"] = bool(res and res.get("signatures")) if not err else None
        out["positions"].append(rec)
    if args.stop_after == "positions":
        return finish(s, out, args, log)

    # References at definition sites.
    out["refs"] = []
    for r in plan["refs"]:
        path, _ = tab(r["file"])
        res, err = timed("references", "textDocument/references",
                         {"textDocument": {"uri": path_to_uri(path)}, "position": {"line": r["line"], "character": r["col16"]},
                          "context": {"includeDeclaration": True}})
        locations = sorted({(os.path.relpath(uri_to_path(loc["uri"]), project), loc["range"]["start"]["line"],
                             loc["range"]["start"]["character"]) for loc in (res or [])})
        out["refs"].append(dict(r, count=None if err else len(locations), locations=None if err else locations, error=err))

    # Workspace symbols.
    out["wsym"] = []
    for w in plan["wsym"]:
        res, err = timed("workspace_symbol", "workspace/symbol", {"query": w["name"]})
        hit = False
        for sym in res or []:
            loc = sym.get("location") or {}
            if sym.get("name") == w["name"] and loc.get("uri") and os.path.realpath(uri_to_path(loc["uri"])) == abspath(w["file"]):
                hit = True
        out["wsym"].append(dict(w, hit=hit, results=len(res or []), error=err))
    log("references and symbols done")

    # Completion while typing: delete the identifier, complete, type its first character, complete
    # again (ranking as a client shows it), restore it.
    for p, rec in zip(plan["positions"], out["positions"]):
        if s.client.closed:
            break
        path, _ = tab(p["file"])
        doc = {"uri": path_to_uri(path)}
        start = {"line": p["line"], "character": p["col16"]}
        end = {"line": p["line"], "character": p["end16"]}
        s.change(path, start, end, "")
        res, err = timed("completion", "textDocument/completion",
                         {"textDocument": doc, "position": start, "context": {"triggerKind": 1}})
        if err:
            rec["completion_error"] = err
        else:
            rec["rank0"], rec["items0"], _ = completion_rank(res, p["name"], "")
        s.change(path, start, start, p["name"][0])
        typed = {"line": p["line"], "character": p["col16"] + 1}
        res, err = timed("completion", "textDocument/completion",
                         {"textDocument": doc, "position": typed, "context": {"triggerKind": 1}})
        if not err:
            rec["rank1"], rec["items1"], rec["shown1"] = completion_rank(res, p["name"], p["name"][0])
        s.change(path, start, typed, p["name"])
        s.pump(0)
    for path in tabs:
        s.diagnostics_of(path, s.versions[path], timeout=args.diag_timeout)
    log(f"{len(out['positions'])} positions")

    # Seeded errors.
    out["seeds"] = []
    for seed in plan["seeds"]:
        path, _ = tab(seed["file"])
        at = {"line": seed["after_line"], "character": seed["after_col16"]}
        version = s.change(path, at, at, seed["text"])
        latency, diags = s.diagnostics_of(path, version, timeout=args.diag_timeout, settle=1.0)
        line = seed["after_line"] + 1
        lo, hi = seed["stmt_start16"], seed["stmt_end16"]
        rlo, rhi = seed["rustc_span"]

        def on_line(d, a, b):
            r = d["range"]
            if r["start"]["line"] > line or r["end"]["line"] < line:
                return False
            start = r["start"]["character"] if r["start"]["line"] == line else 0
            end = r["end"]["character"] if r["end"]["line"] == line else 10**6
            return start <= b and end >= a

        errs = [d for d in diags or [] if d.get("severity", 1) == 1]
        rec = dict(seed, latency_ms=None if latency is None else round(latency * 1000, 1),
                   detected=any(on_line(d, lo, hi) for d in errs),
                   detected_at_rustc_span=any(on_line(d, rlo, rhi) for d in errs),
                   messages=[d["message"][:120] for d in diags or [] if on_line(d, 0, 10**6)])
        if latency is not None:
            lat["seed_diagnostics"].append(rec["latency_ms"])
        out["seeds"].append(rec)
        end = {"line": seed["after_line"] + 1, "character": seed["stmt_end16"]}
        version = s.change(path, at, end, "")
        s.diagnostics_of(path, version, timeout=args.diag_timeout)
    log(f"seeds: {sum(r['detected'] for r in out['seeds'])}/{len(out['seeds'])}")

    # 200 one-character edits in a large file: edit-to-diagnostics latency and RSS growth.
    site = plan["edit_site"]
    if site:
        path, _ = tab(site["file"])
        s.pump(2)
        out["rss_before_edits_kb"] = s.rss_kb()
        every = max(1, plan["edits"] // plan["edit_samples"])
        pos = {"line": site["line"], "character": site["col16"]}
        after = {"line": site["line"], "character": site["col16"] + 1}
        for i in range(plan["edits"]):
            version = s.change(path, pos, pos, "x") if i % 2 == 0 else s.change(path, pos, after, "")
            if (i + 1) % every == 0:
                latency, _ = s.diagnostics_of(path, version, timeout=args.diag_timeout)
                if latency is None:
                    errors["edit_diagnostics"] += 1
                else:
                    lat["edit_diagnostics"].append(round(latency * 1000, 1))
            else:
                if s.pull:
                    s.client.request_async("textDocument/diagnostic", {"textDocument": {"uri": path_to_uri(path)}})
                s.pump(0.05)
        s.diagnostics_of(path, s.versions[path], timeout=args.diag_timeout)
        s.pump(2)
        out["rss_after_edits_kb"] = s.rss_kb()
        log(f"edits: rss {out['rss_before_edits_kb'] // 1024} -> {out['rss_after_edits_kb'] // 1024} MiB")

    # Diagnostics precision on code that compiles.
    out["precision"] = []
    for rel in plan["precision_files"]:
        if s.client.closed:
            break
        path, opened = tab(rel)
        latency, diags = opened or s.diagnostics_of(path, s.versions[path], timeout=args.diag_timeout)
        errs = [d for d in diags or [] if d.get("severity", 1) == 1]
        out["precision"].append({
            "file": rel,
            "lines": s.texts[path].count("\n") + 1,
            "timeout": latency is None,
            "errors": len(errs),
            "examples": [(d["range"]["start"]["line"], str(d.get("code")), d["message"][:160]) for d in errs[:40]],
        })
    log(f"precision: {sum(f['errors'] for f in out['precision'])} errors in {len(out['precision'])} files")

    finish(s, out, args, log)


def finish(s, out, args, log):
    out["peak_rss_kb"] = max(s.tree_peak_kb, s.client.hwm_kb() or 0)
    out["cpu_total_s"] = s.cpu_s()
    out["rss_timeline_kb"] = s.tree_samples[:: max(1, len(s.tree_samples) // 80)]
    out["crashed"] = s.client.closed
    out["exit_code"] = s.client.shutdown()
    out["panics"] = count_panics(s.stderr_path)
    out["wall_s"] = round(time.monotonic() - s.t0, 1)
    out["errors"] = dict(out["errors"])
    with open(args.out, "w") as f:
        json.dump(out, f, indent=1)
    log(f"done: wall {out['wall_s']}s, peak {out['peak_rss_kb'] // 1024} MiB")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("prepare")
    p.add_argument("--project", required=True)
    p.add_argument("--name", required=True)
    p.add_argument("--entry", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--target-dir")
    p.add_argument("--quick", action="store_true")
    p.add_argument("--ctors", type=int, default=0, help="extra `Type::default`/`Type::new` positions (category ctor)")
    p = sub.add_parser("run")
    p.add_argument("--server", choices=["rover", "ra"], required=True)
    p.add_argument("--binary", required=True)
    p.add_argument("--plan", required=True)
    p.add_argument("--out", required=True)
    p.add_argument("--log-dir", required=True)
    p.add_argument("--init-options", default="{}", help="JSON initializationOptions for rover")
    p.add_argument("--ready-timeout", type=float, default=600)
    p.add_argument("--diag-timeout", type=float, default=60)
    p.add_argument("--request-timeout", type=float, default=30)
    p.add_argument("--tabs", type=int, default=8, help="documents kept open after the steady-state RSS measurement")
    p.add_argument("--stop-after", choices=["positions"], help="end the run after the given step (for profiling)")
    args = parser.parse_args()
    if args.command == "prepare":
        prepare(args)
    else:
        run(args)


if __name__ == "__main__":
    main()
