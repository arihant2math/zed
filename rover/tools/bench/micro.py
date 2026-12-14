#!/usr/bin/env python3
"""Focused single-metric micro-benchmarks for Rover optimization tasks (P01-P10).

Each subcommand reuses the cached plans in WORKDIR/bench-full (default /tmp/qa) and drives
`rover-lsp` or `rust-analyzer` through `bench.py`'s `BenchSession`, finishing in ~15-60 s so
optimization tasks can iterate and verify targets quickly before running `scoreboard.sh --quick`.

Usage:
  micro.py <subcommand> [--server rover|ra] [--binary PATH] [--project NAME] [--workdir /tmp/qa] [--json OUT]

Subcommands:
  edit-diag   1-char edit-to-diagnostics latency on the largest file + hover-after-edit scaling
  edit-loop   the scoreboard's 200 one-character edits and seeded errors (edit-to-diagnostics)
  semtok      textDocument/semanticTokens/full latency on large / macro-heavy files
  semtok-plan the scoreboard's semanticTokens/full workload over the plan's per-file request files
  docsym      textDocument/documentSymbol latency on macro-heavy files
  wsym        workspace/symbol latency over plan queries
  refs        textDocument/references latency over plan reference targets (incl. macro_rules!)
  inlay       textDocument/inlayHint latency over whole large files
  completion  textDocument/completion latency with N open files + cancellation count
  startup     time to ready, time to loaded-project diagnostics, CPU until ready, RSS at ready
  memory      RSS at ready, steady-state RSS after opening sampled files, peak VmHWM
  edit-memory RSS growth over the scoreboard's 1-char edit loop on the plan's edit site
  hover       textDocument/hover latency over the plan positions in an idle server
"""

import argparse
import json
import os
import shutil
import subprocess
import sys
import time

sys.dont_write_bytecode = True
HERE = os.path.dirname(os.path.abspath(__file__))
ROVER_DIR = os.path.realpath(os.path.join(HERE, "..", ".."))
sys.path.insert(0, HERE)
from bench import BenchSession, full_range, percentile, tree_cpu_s, tree_rss_kb  # noqa: E402
from lsp_client import path_to_uri  # noqa: E402

ENTRIES = {
    "ripgrep": "crates/core/main.rs",
    "serde": "serde/src/lib.rs",
    "tokio": "tokio/src/lib.rs",
    "clap": "src/lib.rs",
    "rustlings-sol": "solutions/00_intro/intro1.rs",
}

DEFAULT_PROJECTS = {
    "edit-diag": "ripgrep",
    "edit-loop": "clap",
    "semtok": "serde",
    "semtok-plan": "serde",
    "docsym": "serde",
    "wsym": "clap",
    "refs": "tokio",
    "inlay": "ripgrep",
    "completion": "serde",
    "startup": "clap",
    "memory": "ripgrep",
    "edit-memory": "clap",
    "hover": "serde",
}


def default_binary(server):
    if server == "ra":
        return subprocess.check_output(["rustup", "which", "rust-analyzer"], text=True).strip()
    target_dir = os.environ.get("CARGO_TARGET_DIR") or os.path.join(ROVER_DIR, "target")
    return os.path.join(target_dir, "release", "rover-lsp")


def load_plan(workdir, project):
    for mode in ("bench-full", "bench-quick"):
        path = os.path.join(workdir, mode, f"{project}.plan.json")
        if os.path.isfile(path):
            with open(path) as f:
                return json.load(f)
    plan_dir = os.path.join(workdir, "bench-full")
    os.makedirs(plan_dir, exist_ok=True)
    plan_path = os.path.join(plan_dir, f"{project}.plan.json")
    subprocess.run(
        [
            sys.executable,
            os.path.join(HERE, "bench.py"),
            "prepare",
            "--project",
            os.path.join(workdir, project),
            "--name",
            project,
            "--entry",
            ENTRIES[project],
            "--out",
            plan_path,
        ],
        check=True,
    )
    with open(plan_path) as f:
        return json.load(f)


def start_session(server, binary, plan, log_dir, tag):
    project = plan["project"]
    target_dir = os.path.join(os.path.dirname(project), "target-" + plan["name"])
    s = BenchSession(server, project, binary, log_dir, f"micro-{plan['name']}-{tag}", target_dir)
    s.initialize({"checkOnSave": False} if server == "ra" else {})
    s.pump(600, lambda: s.ready_at is not None)
    return s


def warm_entry(s, plan):
    entry = os.path.realpath(os.path.join(plan["project"], plan["entry"]))
    s.diagnostics_of(entry, s.open(entry), timeout=120)
    return entry


def summarize(values):
    vals = [v for v in values if v is not None]
    if not vals:
        return {"n": 0, "p50": None, "p95": None, "max": None}
    return {
        "n": len(vals),
        "p50": round(percentile(vals, 0.5), 1),
        "p95": round(percentile(vals, 0.95), 1),
        "max": round(max(vals), 1),
    }


def vm_hwm_mib(pid):
    try:
        with open(f"/proc/{pid}/status") as f:
            for line in f:
                if line.startswith("VmHWM:"):
                    return int(line.split()[1]) // 1024
    except OSError:
        pass
    return 0


def cmd_edit_diag(args, plan):
    project = plan["project"]
    site = plan["edit_site"]
    edited = os.path.realpath(os.path.join(project, site["file"]))
    files = [edited] + [
        os.path.realpath(os.path.join(project, f))
        for f in plan["open_files"]
        if f != site["file"]
    ]
    at = {"line": site["line"], "character": site["col16"]}
    after = {"line": site["line"], "character": site["col16"] + 1}
    doc = {"uri": path_to_uri(edited)}

    results = {"project": plan["name"], "server": args.server, "file": site["file"], "counts": {}}
    for count in [int(c) for c in args.open_counts.split(",")]:
        s = start_session(args.server, args.binary, plan, args.log_dir, f"edit-diag-{count}")
        for fp in files[:count]:
            s.diagnostics_of(fp, s.open(fp), timeout=120)
        s.pump(1.0)
        diag_ms, hover_ms = [], []
        for _ in range(args.edits):
            t0 = time.monotonic()
            v = s.change(edited, at, at, "x")
            h_lat, _, h_err = s.request("textDocument/hover", {"textDocument": doc, "position": at}, 60)
            if h_err is None and h_lat is not None:
                hover_ms.append(h_lat * 1000)
            _, diags = s.diagnostics_of(edited, v, timeout=120)
            if diags is not None:
                diag_ms.append((time.monotonic() - t0) * 1000)
            v2 = s.change(edited, at, after, "")
            s.diagnostics_of(edited, v2, timeout=120)
        s.client.shutdown()
        results["counts"][str(count)] = {
            "diag_ms": summarize(diag_ms),
            "hover_after_edit_ms": summarize(hover_ms),
        }
        d = results["counts"][str(count)]["diag_ms"]
        h = results["counts"][str(count)]["hover_after_edit_ms"]
        print(
            f"edit-diag {plan['name']}/{args.server} open={count}: "
            f"diag p50={d['p50']}ms p95={d['p95']}ms max={d['max']}ms | "
            f"hover-after-edit p50={h['p50']}ms max={h['max']}ms",
            flush=True,
        )
    return results


def cmd_edit_loop(args, plan):
    """The scoreboard's edit-to-diagnostics workload: with `--open-count` documents open, insert and delete
    a character every 50 ms and time every `edits / edit_samples`-th edit, then insert and remove every
    seeded error."""
    project = plan["project"]
    site = plan["edit_site"]
    abspath = lambda rel: os.path.realpath(os.path.join(project, rel))  # noqa: E731
    edited = abspath(site["file"])
    others = [abspath(f) for f in plan["open_files"] if f != site["file"]]
    s = start_session(args.server, args.binary, plan, args.log_dir, "edit-loop")
    opened = others[: args.open_count - 1] + [edited]
    for fp in opened:
        s.diagnostics_of(fp, s.open(fp), timeout=120)
    s.pump(2)
    print(f"edit-loop: editing {site['file']}", flush=True)

    edit_ms = []
    every = max(1, plan["edits"] // plan["edit_samples"])
    pos = {"line": site["line"], "character": site["col16"]}
    after = {"line": site["line"], "character": site["col16"] + 1}
    for i in range(plan["edits"]):
        version = s.change(edited, pos, pos, "x") if i % 2 == 0 else s.change(edited, pos, after, "")
        if (i + 1) % every == 0:
            latency, _ = s.diagnostics_of(edited, version, timeout=120)
            if latency is not None:
                edit_ms.append(latency * 1000)
        else:
            s.pump(0.05)
    s.diagnostics_of(edited, s.versions[edited], timeout=120)
    print("edit-loop: seeding errors", flush=True)

    seed_ms = []
    for seed in plan["seeds"]:
        path = abspath(seed["file"])
        if path not in s.versions:
            s.diagnostics_of(path, s.open(path), timeout=120)
        at = {"line": seed["after_line"], "character": seed["after_col16"]}
        version = s.change(path, at, at, seed["text"])
        latency, _ = s.diagnostics_of(path, version, timeout=120, settle=1.0)
        if latency is not None:
            seed_ms.append(latency * 1000)
        end = {"line": seed["after_line"] + 1, "character": seed["stmt_end16"]}
        s.diagnostics_of(path, s.change(path, at, end, ""), timeout=120)
    s.client.shutdown()
    res = {
        "project": plan["name"],
        "server": args.server,
        "file": site["file"],
        "edit_ms": summarize(edit_ms),
        "seed_ms": summarize(seed_ms),
    }
    e, d = res["edit_ms"], res["seed_ms"]
    print(
        f"edit-loop {plan['name']}/{args.server}: edit p50={e['p50']}ms p95={e['p95']}ms max={e['max']}ms | "
        f"seeded p50={d['p50']}ms p95={d['p95']}ms max={d['max']}ms (n={d['n']})",
        flush=True,
    )
    return res


def cmd_semtok(args, plan):
    project = plan["project"]
    default_files = {
        "serde": [
            "serde_core/src/de/impls.rs",
            "serde_derive/src/de/identifier.rs",
            "serde_derive/src/ser.rs",
        ],
        "ripgrep": [
            "crates/core/flags/defs.rs",
            "crates/globset/src/glob.rs",
            "crates/printer/src/standard.rs",
        ],
        "clap": [
            "clap_derive/src/item.rs",
            "clap_derive/src/derives/subcommand.rs",
            "tests/builder/help.rs",
        ],
    }
    rel_files = default_files.get(plan["name"], plan["open_files"][:10])
    paths = [os.path.realpath(os.path.join(project, f)) for f in rel_files if os.path.isfile(os.path.join(project, f))]
    s = start_session(args.server, args.binary, plan, args.log_dir, "semtok")
    warm_entry(s, plan)
    for fp in paths:
        s.diagnostics_of(fp, s.open(fp), timeout=120)
    s.pump(0.5)
    cold, warm = [], []
    for rep in range(args.reps):
        for fp in paths:
            lat, _, err = s.request("textDocument/semanticTokens/full", {"textDocument": {"uri": path_to_uri(fp)}}, 120)
            ms = None if (err is not None or lat is None) else lat * 1000
            (cold if rep == 0 else warm).append(ms)
    s.client.shutdown()
    res = {"project": plan["name"], "server": args.server, "files": rel_files, "cold_ms": summarize(cold), "warm_ms": summarize(warm)}
    print(
        f"semtok {plan['name']}/{args.server}: "
        f"cold p50={res['cold_ms']['p50']}ms max={res['cold_ms']['max']}ms | "
        f"warm p50={res['warm_ms']['p50']}ms max={res['warm_ms']['max']}ms",
        flush=True,
    )
    return res


def cmd_semtok_plan(args, plan):
    """The scoreboard's semantic tokens workload: open and close every plan file, then reopen the first
    `per_file_requests` of them with at most 8 tabs and time `semanticTokens/full` after the diagnostics
    and document symbols of each."""
    project = plan["project"]
    abspath = lambda rel: os.path.realpath(os.path.join(project, rel))  # noqa: E731
    s = start_session(args.server, args.binary, plan, args.log_dir, "semtok-plan")
    warm_entry(s, plan)
    s.close(os.path.realpath(os.path.join(project, plan["entry"])))
    open_files = [abspath(rel) for rel in plan["open_files"]]
    for path in open_files:
        s.diagnostics_of(path, s.open(path), timeout=120)
    s.pump(1)
    for path in open_files:
        s.close(path)
    s.pump(1)
    tabs = []
    samples = []
    for rel in plan["open_files"][: plan["per_file_requests"]]:
        path = abspath(rel)
        while len(tabs) >= 8:
            s.close(tabs.pop(0))
        tabs.append(path)
        s.diagnostics_of(path, s.open(path), timeout=120)
        doc = {"textDocument": {"uri": path_to_uri(path)}}
        s.request("textDocument/documentSymbol", doc, 60)
        lat, _, err = s.request("textDocument/semanticTokens/full", doc, 120)
        if err is None and lat is not None:
            samples.append((lat * 1000, rel))
        s.request("textDocument/inlayHint", dict(doc, range=full_range(s.texts[path])), 60)
    s.client.shutdown()
    res = {"project": plan["name"], "server": args.server, "ms": summarize([ms for ms, _ in samples])}
    res["files"] = samples
    for ms, rel in samples:
        print(f"  {ms:7.1f} ms  {rel}", flush=True)
    r = res["ms"]
    print(
        f"semtok-plan {plan['name']}/{args.server}: p50={r['p50']}ms p95={r['p95']}ms max={r['max']}ms (n={r['n']})",
        flush=True,
    )
    return res


def cmd_docsym(args, plan):
    project = plan["project"]
    default_files = {
        "serde": [
            "serde_core/src/de/value.rs",
            "serde_core/src/de/impls.rs",
            "serde/src/private/de.rs",
        ],
        "ripgrep": [
            "crates/core/flags/defs.rs",
            "crates/globset/src/glob.rs",
            "crates/ignore/src/walk.rs",
        ],
    }
    rel_files = default_files.get(plan["name"], plan["open_files"][:10])
    paths = [os.path.realpath(os.path.join(project, f)) for f in rel_files if os.path.isfile(os.path.join(project, f))]
    s = start_session(args.server, args.binary, plan, args.log_dir, "docsym")
    warm_entry(s, plan)
    for fp in paths:
        s.diagnostics_of(fp, s.open(fp), timeout=120)
    s.pump(0.5)
    lats = []
    for _ in range(args.reps):
        for fp in paths:
            lat, _, err = s.request("textDocument/documentSymbol", {"textDocument": {"uri": path_to_uri(fp)}}, 60)
            if err is None and lat is not None:
                lats.append(lat * 1000)
    s.client.shutdown()
    res = {"project": plan["name"], "server": args.server, "files": rel_files, "docsym_ms": summarize(lats)}
    d = res["docsym_ms"]
    print(f"docsym {plan['name']}/{args.server}: p50={d['p50']}ms p95={d['p95']}ms max={d['max']}ms", flush=True)
    return res


def cmd_wsym(args, plan):
    s = start_session(args.server, args.binary, plan, args.log_dir, "wsym")
    warm_entry(s, plan)
    s.pump(0.5)
    lats = []
    hits = 0
    total = 0
    for rep in range(args.reps):
        for w in plan["wsym"]:
            lat, res_list, err = s.request("workspace/symbol", {"query": w["name"]}, 60)
            if err is None and lat is not None:
                lats.append(lat * 1000)
                if rep == 0:
                    total += 1
                    if res_list:
                        hits += 1
    s.client.shutdown()
    res = {"project": plan["name"], "server": args.server, "wsym_ms": summarize(lats), "hits": hits, "total": total}
    d = res["wsym_ms"]
    print(f"wsym {plan['name']}/{args.server}: p50={d['p50']}ms p95={d['p95']}ms max={d['max']}ms (hits={hits}/{total})", flush=True)
    return res


def cmd_refs(args, plan):
    project = plan["project"]
    s = start_session(args.server, args.binary, plan, args.log_dir, "refs")
    warm_entry(s, plan)
    s.pump(0.5)
    lats = []
    details = []
    for r in plan["refs"]:
        fp = os.path.realpath(os.path.join(project, r["file"]))
        s.open(fp)
        lat, res_list, err = s.request(
            "textDocument/references",
            {
                "textDocument": {"uri": path_to_uri(fp)},
                "position": {"line": r["line"], "character": r["col16"]},
                "context": {"includeDeclaration": True},
            },
            120,
        )
        s.close(fp)
        ms = None if (err is not None or lat is None) else round(lat * 1000, 1)
        if ms is not None:
            lats.append(ms)
        details.append({"name": r["name"], "kind": r["kind"], "ms": ms, "count": len(res_list or []), "err": err})
    s.client.shutdown()
    res = {"project": plan["name"], "server": args.server, "refs_ms": summarize(lats), "details": details}
    d = res["refs_ms"]
    worst = max(details, key=lambda x: x["ms"] or 0)
    print(
        f"refs {plan['name']}/{args.server}: p50={d['p50']}ms p95={d['p95']}ms max={d['max']}ms "
        f"(worst={worst['name']} {worst['kind']} {worst['ms']}ms count={worst['count']})",
        flush=True,
    )
    return res


def cmd_inlay(args, plan):
    project = plan["project"]
    default_files = {
        "ripgrep": [
            "crates/core/flags/defs.rs",
            "crates/printer/src/standard.rs",
            "crates/ignore/src/walk.rs",
        ],
        "serde": [
            "serde_derive/src/internals/attr.rs",
            "serde/src/private/de.rs",
            "test_suite/tests/test_de.rs",
        ],
    }
    rel_files = default_files.get(plan["name"], plan["open_files"][:10])
    paths = [os.path.realpath(os.path.join(project, f)) for f in rel_files if os.path.isfile(os.path.join(project, f))]
    s = start_session(args.server, args.binary, plan, args.log_dir, "inlay")
    warm_entry(s, plan)
    for fp in paths:
        s.diagnostics_of(fp, s.open(fp), timeout=120)
    s.pump(0.5)
    lats = []
    for _ in range(args.reps):
        for fp in paths:
            lat, _, err = s.request(
                "textDocument/inlayHint",
                {
                    "textDocument": {"uri": path_to_uri(fp)},
                    "range": full_range(s.texts[fp]),
                },
                60,
            )
            if err is None and lat is not None:
                lats.append(lat * 1000)
    s.client.shutdown()
    res = {"project": plan["name"], "server": args.server, "files": rel_files, "inlay_ms": summarize(lats)}
    d = res["inlay_ms"]
    print(f"inlay {plan['name']}/{args.server}: p50={d['p50']}ms p95={d['p95']}ms max={d['max']}ms", flush=True)
    return res


def cmd_completion(args, plan):
    project = plan["project"]
    s = start_session(args.server, args.binary, plan, args.log_dir, f"comp-{args.open_count}")
    warm_entry(s, plan)
    opened = []
    for f in plan["open_files"][: args.open_count]:
        fp = os.path.realpath(os.path.join(project, f))
        if fp not in opened:
            s.diagnostics_of(fp, s.open(fp), timeout=120)
            opened.append(fp)
    s.pump(0.5)
    lats = []
    errors = 0
    for pos in plan["positions"][: args.max_positions]:
        fp = os.path.realpath(os.path.join(project, pos["file"]))
        if fp not in opened:
            if len(opened) >= max(args.open_count, 1):
                s.close(opened.pop(0))
            s.diagnostics_of(fp, s.open(fp), timeout=120)
            opened.append(fp)
        start = {"line": pos["line"], "character": pos["col16"]}
        end = {"line": pos["line"], "character": pos["col16"] + len(pos["name"])}
        s.change(fp, start, end, "")
        for prefix in ("", pos["name"][:1]):
            if prefix:
                s.change(fp, start, start, prefix)
            cur = {"line": pos["line"], "character": pos["col16"] + len(prefix)}
            lat, _, err = s.request(
                "textDocument/completion",
                {"textDocument": {"uri": path_to_uri(fp)}, "position": cur, "context": {"triggerKind": 1}},
                60,
            )
            if err is not None or lat is None:
                errors += 1
            else:
                lats.append(lat * 1000)
        end_restore = {"line": pos["line"], "character": pos["col16"] + 1}
        s.change(fp, start, end_restore, pos["name"])
    s.client.shutdown()
    res = {
        "project": plan["name"],
        "server": args.server,
        "open_count": args.open_count,
        "completion_ms": summarize(lats),
        "errors": errors,
    }
    d = res["completion_ms"]
    print(
        f"completion {plan['name']}/{args.server} open={args.open_count}: "
        f"p50={d['p50']}ms p95={d['p95']}ms max={d['max']}ms errors={errors}",
        flush=True,
    )
    return res


def cmd_startup(args, plan):
    project = plan["project"]
    target_dir = os.path.join(os.path.dirname(project), "target-" + plan["name"])
    s = BenchSession(args.server, project, args.binary, args.log_dir, f"micro-{plan['name']}-startup", target_dir)
    s.initialize({"checkOnSave": False} if args.server == "ra" else {})
    entry = os.path.realpath(os.path.join(project, plan["entry"]))
    v = s.open(entry)
    s.pump(600, lambda: s.ready_at is not None)
    ready_s = s.elapsed(s.ready_at)
    cpu_ready_s = tree_cpu_s(s.client.proc.pid)
    rss_ready_mib = tree_rss_kb(s.client.proc.pid) // 1024
    if s.pull:
        latency, _ = s.diagnostics_of(entry, v, timeout=180)
        ready_diag_s = None if latency is None else s.elapsed(time.monotonic())
    else:
        s.pump(180, lambda: s.ready_at and any(t >= s.ready_at for t, _, _ in s.diagnostics.get(entry, [])))
        after = [t for t, _, _ in s.diagnostics.get(entry, []) if s.ready_at and t >= s.ready_at]
        ready_diag_s = s.elapsed(after[0]) if after else None
    rss_after_diag_mib = tree_rss_kb(s.client.proc.pid) // 1024
    s.client.shutdown()
    res = {
        "project": plan["name"],
        "server": args.server,
        "ready_s": ready_s,
        "ready_diag_s": ready_diag_s,
        "cpu_until_ready_s": cpu_ready_s,
        "rss_at_ready_mib": rss_ready_mib,
        "rss_after_diag_mib": rss_after_diag_mib,
    }
    print(
        f"startup {plan['name']}/{args.server}: ready={ready_s}s ready_diag={ready_diag_s}s "
        f"cpu_ready={cpu_ready_s}s rss_ready={rss_ready_mib}MiB rss_after_diag={rss_after_diag_mib}MiB",
        flush=True,
    )
    return res


def cmd_memory(args, plan):
    project = plan["project"]
    old_arena = os.environ.get("MALLOC_ARENA_MAX")
    if args.malloc_arena_max is not None:
        os.environ["MALLOC_ARENA_MAX"] = str(args.malloc_arena_max)
    try:
        s = start_session(args.server, args.binary, plan, args.log_dir, "memory")
        rss_ready = tree_rss_kb(s.client.proc.pid) // 1024
        entry = warm_entry(s, plan)
        rss_after_defmap = tree_rss_kb(s.client.proc.pid) // 1024
        files = [os.path.realpath(os.path.join(project, f)) for f in plan["open_files"]][: args.max_files]
        for fp in files:
            if fp != entry:
                s.diagnostics_of(fp, s.open(fp), timeout=120)
                s.close(fp)
        steady_rss = tree_rss_kb(s.client.proc.pid) // 1024
        peak_hwm = vm_hwm_mib(s.client.proc.pid)
        s.client.shutdown()
    finally:
        if args.malloc_arena_max is not None:
            if old_arena is None:
                os.environ.pop("MALLOC_ARENA_MAX", None)
            else:
                os.environ["MALLOC_ARENA_MAX"] = old_arena
    res = {
        "project": plan["name"],
        "server": args.server,
        "files_opened": len(files),
        "malloc_arena_max": args.malloc_arena_max,
        "rss_ready_mib": rss_ready,
        "rss_after_defmap_mib": rss_after_defmap,
        "steady_rss_mib": steady_rss,
        "peak_hwm_mib": peak_hwm,
    }
    print(
        f"memory {plan['name']}/{args.server} ({len(files)} files, arena={args.malloc_arena_max}): "
        f"ready={rss_ready}MiB after_defmap={rss_after_defmap}MiB steady={steady_rss}MiB peak_hwm={peak_hwm}MiB",
        flush=True,
    )
    return res


def cmd_edit_memory(args, plan):
    """The edit loop of `bench.py run`: `--edits` alternating insertions and deletions of one
    character, diagnostics awaited after every tenth edit, RSS sampled at those points."""
    project = plan["project"]
    site = plan["edit_site"]
    edited = os.path.realpath(os.path.join(project, site["file"]))
    others = [os.path.realpath(os.path.join(project, f)) for f in plan["open_files"] if f != site["file"]]
    at = {"line": site["line"], "character": site["col16"]}
    after = {"line": site["line"], "character": site["col16"] + 1}
    s = start_session(args.server, args.binary, plan, args.log_dir, "edit-memory")
    pid = s.client.proc.pid
    for fp in others[: args.open_count - 1] + [edited]:
        s.diagnostics_of(fp, s.open(fp), timeout=120)
    s.pump(2)
    before = tree_rss_kb(pid) // 1024
    timeline = [before]
    every = 10
    diag_ms = []
    for i in range(args.edits):
        version = s.change(edited, at, at, "x") if i % 2 == 0 else s.change(edited, at, after, "")
        if (i + 1) % every == 0:
            latency, _ = s.diagnostics_of(edited, version, timeout=120)
            if latency is not None:
                diag_ms.append(latency * 1000)
            timeline.append(tree_rss_kb(pid) // 1024)
        else:
            s.pump(0.05)
    s.diagnostics_of(edited, s.versions[edited], timeout=120)
    s.pump(2)
    final = tree_rss_kb(pid) // 1024
    s.client.shutdown()
    res = {
        "project": plan["name"],
        "server": args.server,
        "file": site["file"],
        "edits": args.edits,
        "rss_before_mib": before,
        "rss_after_mib": final,
        "growth_mib": final - before,
        "timeline_mib": timeline,
        "diag_ms": summarize(diag_ms),
    }
    print(
        f"edit-memory {plan['name']}/{args.server} ({args.edits} edits): rss {before} -> {final} MiB "
        f"(+{final - before}), diag p50={res['diag_ms']['p50']}ms | timeline {timeline}",
        flush=True,
    )
    return res


def cmd_hover(args, plan):
    project = plan["project"]
    s = start_session(args.server, args.binary, plan, args.log_dir, "hover")
    warm_entry(s, plan)
    opened = set()
    samples = []
    for _ in range(args.reps):
        for p in plan["positions"]:
            path = os.path.realpath(os.path.join(project, p["file"]))
            if path not in opened:
                s.diagnostics_of(path, s.open(path), timeout=120)
                opened.add(path)
            mid = {"line": p["line"], "character": (p["col16"] + p["end16"]) // 2}
            lat, _, err = s.request(
                "textDocument/hover", {"textDocument": {"uri": path_to_uri(path)}, "position": mid}, 60
            )
            if err is None and lat is not None:
                samples.append((lat * 1000, p["file"], p["line"], p["name"]))
    s.client.shutdown()
    res = {"project": plan["name"], "server": args.server, "hover_ms": summarize([x[0] for x in samples])}
    res["slowest"] = sorted(samples, reverse=True)[:10]
    h = res["hover_ms"]
    print(f"hover {plan['name']}/{args.server}: n={h['n']} p50={h['p50']}ms p95={h['p95']}ms max={h['max']}ms", flush=True)
    for ms, f, line, name in res["slowest"]:
        print(f"  {ms:7.1f} ms  {f}:{line + 1} {name}", flush=True)
    return res


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("cmd", choices=list(DEFAULT_PROJECTS.keys()))
    ap.add_argument("--server", choices=["rover", "ra"], default="rover")
    ap.add_argument("--binary", default=None)
    ap.add_argument("--project", default=None)
    ap.add_argument("--workdir", default="/tmp/qa")
    ap.add_argument("--log-dir", default="/tmp")
    ap.add_argument("--json", default=None)
    ap.add_argument("--open-counts", default="1,8")
    ap.add_argument("--edits", type=int, default=5)
    ap.add_argument("--reps", type=int, default=3)
    ap.add_argument("--open-count", type=int, default=8)
    ap.add_argument("--max-positions", type=int, default=15)
    ap.add_argument("--max-files", type=int, default=40)
    ap.add_argument("--malloc-arena-max", type=int, default=None)
    args = ap.parse_args()

    if args.project is None:
        args.project = DEFAULT_PROJECTS[args.cmd]
    if args.binary is None:
        args.binary = default_binary(args.server)
    plan = load_plan(args.workdir, args.project)
    handlers = {
        "edit-diag": cmd_edit_diag,
        "edit-loop": cmd_edit_loop,
        "semtok": cmd_semtok,
        "semtok-plan": cmd_semtok_plan,
        "docsym": cmd_docsym,
        "wsym": cmd_wsym,
        "refs": cmd_refs,
        "inlay": cmd_inlay,
        "completion": cmd_completion,
        "startup": cmd_startup,
        "memory": cmd_memory,
        "edit-memory": cmd_edit_memory,
        "hover": cmd_hover,
    }
    res = handlers[args.cmd](args, plan)
    if args.json:
        with open(args.json, "w") as f:
            json.dump(res, f, indent=2)


if __name__ == "__main__":
    main()
