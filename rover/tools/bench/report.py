#!/usr/bin/env python3
"""Turns the raw runs of `bench.py run` into the scoreboard (JSON and a markdown table).

Usage: report.py --runs DIR --meta META.json --json OUT.json --markdown OUT.md

DIR holds NAME.plan.json, NAME.rover.json and NAME.ra.json per project.
"""

import argparse
import json
import math
import os

SERVERS = ("rover", "ra")
LATENCY_KINDS = [
    ("completion", "completion"),
    ("hover", "hover"),
    ("definition", "go-to-definition"),
    ("references", "find references"),
    ("document_symbol", "document symbols"),
    ("workspace_symbol", "workspace symbol search"),
    ("semantic_tokens", "semantic tokens (full)"),
    ("inlay_hints", "inlay hints (whole file)"),
    ("signature_help", "signature help"),
    ("edit_diagnostics", "edit-to-diagnostics, 1-char edit in a large file"),
    ("seed_diagnostics", "edit-to-diagnostics, seeded error"),
]

# key -> (label, unit, better, absolute tolerance for a tie)
METRICS = {
    "first_diagnostics_s": ("time to first diagnostics", "s", "lower", 0.05),
    "ready_s": ("time to quiescent/ready", "s", "lower", 0.1),
    "ready_diagnostics_s": ("time to diagnostics of the loaded project", "s", "lower", 0.1),
    "cpu_until_ready_s": ("CPU time until ready", "s", "lower", 0.2),
    "peak_rss_mib": ("peak RSS", "MiB", "lower", 20),
    "steady_rss_mib": ("RSS after opening all sampled files", "MiB", "lower", 20),
    "edit_rss_growth_mib": ("RSS growth after 200 one-character edits", "MiB", "lower", 20),
}
for kind, label in LATENCY_KINDS:
    for q in ("p50", "p95", "max"):
        METRICS[f"{kind}_{q}_ms"] = (f"{label} {q}", "ms", "lower", 2)
METRICS.update({
    "request_errors": ("request errors and timeouts", "", "lower", 0),
    "completion_recall_pct": ("completion recall: expected item offered", "%", "higher", 1),
    "completion_top1_pct": ("completion ranking: expected item first (1 char typed)", "%", "higher", 1),
    "completion_top5_pct": ("completion ranking: expected item in top 5 (1 char typed)", "%", "higher", 1),
    "completion_mrr": ("completion ranking: mean reciprocal rank (1 char typed)", "", "higher", 0.01),
    "goto_present_pct": ("go-to-definition: a target returned", "%", "higher", 1),
    "goto_accuracy_pct": ("go-to-definition accuracy vs unique-name grep truth", "%", "higher", 1),
    "hover_type_pct": ("hover shows a type (code block, no unknown)", "%", "higher", 1),
    "signature_present_pct": ("signature help present at method calls", "%", "higher", 1),
    "references_recall_pct": ("find references: recall vs grep count (unique names)", "%", "higher", 1),
    "references_exact_pct": ("find references: count equals grep count", "%", "higher", 1),
    "workspace_symbol_hit_pct": ("workspace symbol: definition found (type names)", "%", "higher", 1),
    "false_errors_per_kloc": ("false errors per 1k lines on compiling code", "", "lower", 0.05),
    "files_with_false_errors_pct": ("files with a false error", "%", "lower", 1),
    "seeded_recall_pct": ("seeded errors reported at the right range", "%", "higher", 1),
    "seeded_rustc_span_pct": ("seeded errors reported overlapping rustc's primary span", "%", "higher", 1),
    "crashed": ("server crashed", "", "lower", 0),
    "panics": ("panics logged by the server", "", "lower", 0),
})
GEOMEAN = {"first_diagnostics_s", "ready_s", "ready_diagnostics_s", "cpu_until_ready_s", "peak_rss_mib", "steady_rss_mib"}
MEAN = {"edit_rss_growth_mib"}
CATEGORIES = [
    ("Startup", ["first_diagnostics_s", "ready_s", "ready_diagnostics_s", "cpu_until_ready_s"]),
    ("Memory", ["peak_rss_mib", "steady_rss_mib", "edit_rss_growth_mib"]),
    ("Latency", [f"{k}_{q}_ms" for k, _ in LATENCY_KINDS for q in ("p50", "p95", "max")] + ["request_errors"]),
    ("Quality", [
        "completion_recall_pct", "completion_top1_pct", "completion_top5_pct", "completion_mrr", "goto_present_pct",
        "goto_accuracy_pct", "hover_type_pct", "signature_present_pct", "references_recall_pct", "references_exact_pct",
        "workspace_symbol_hit_pct", "false_errors_per_kloc", "files_with_false_errors_pct", "seeded_recall_pct",
        "seeded_rustc_span_pct", "crashed", "panics",
    ]),
]


def pct(n, d):
    return None if not d else round(100.0 * n / d, 1)


def quantile(xs, q):
    xs = sorted(xs)
    return None if not xs else xs[min(len(xs) - 1, int(len(xs) * q))]


def has_type(hover):
    return bool(hover) and "```" in hover and not any(u in hover for u in ("{unknown}", "<unknown>"))


def binding_sites(ra, root):
    """Positions rust-analyzer resolves to themselves (new bindings): excluded from completion scores."""
    return {
        (p["file"], p["line"], p["col16"])
        for p in ra["positions"]
        if any(d["path"] == os.path.join(root, p["file"]) and d["line"] == p["line"] for d in p.get("definition") or [])
    }


def mib(kb):
    return None if kb is None else round(kb / 1024)


def project_scalars(run):
    before, after = run.get("rss_before_edits_kb"), run.get("rss_after_edits_kb")
    return {
        "first_diagnostics_s": run.get("first_diagnostics_s"),
        "ready_s": run.get("ready_s"),
        "ready_diagnostics_s": run.get("ready_diagnostics_s"),
        "cpu_until_ready_s": run.get("cpu_until_ready_s"),
        "peak_rss_mib": mib(run.get("peak_rss_kb")),
        "steady_rss_mib": mib(run.get("steady_rss_kb")),
        "edit_rss_growth_mib": None if before is None or after is None else round((after - before) / 1024),
    }


def pooled_metrics(pairs, server):
    """Latency and quality metrics over the (plan, runs) pairs, pooling samples across projects."""
    lat = {k: [] for k, _ in LATENCY_KINDS}
    c = dict.fromkeys(
        "comp_n comp_hit top1 top5 rr pos_n goto hover_type truth_n truth_ok sig_n sig_ok ref_n ref_recall ref_exact "
        "ws_n ws_hit lines false_errors files files_with_errors seed_n seed_ok seed_span errors crashed panics".split(), 0
    )
    for plan, runs in pairs:
        run = runs[server]
        bindings = binding_sites(runs["ra"], plan["project"]) if "ra" in runs else set()
        for kind in lat:
            lat[kind] += run["lat"].get(kind, [])
        c["errors"] += sum(run.get("errors", {}).values())
        c["crashed"] += bool(run.get("crashed"))
        c["panics"] += run.get("panics") or 0
        for p in run["positions"]:
            c["pos_n"] += 1
            c["goto"] += bool(p.get("definition"))
            c["hover_type"] += has_type(p.get("hover"))
            if "signature" in p:
                c["sig_n"] += 1
                c["sig_ok"] += bool(p["signature"])
            if p.get("truth"):
                c["truth_n"] += 1
                t = p["truth"]
                c["truth_ok"] += any(d["path"] == t["path"] and abs(d["line"] - t["line"]) <= 1 for d in p.get("definition") or [])
            if (p["file"], p["line"], p["col16"]) in bindings:
                continue
            c["comp_n"] += 1
            c["comp_hit"] += p.get("rank0") is not None
            rank = p.get("rank1")
            if rank is not None:
                c["top1"] += rank == 0
                c["top5"] += rank < 5
                c["rr"] += 1.0 / (rank + 1)
        for r in run["refs"]:
            c["ref_n"] += 1
            if r.get("count") is not None and r["grep_count"]:
                c["ref_recall"] += min(r["count"], r["grep_count"]) / r["grep_count"]
                c["ref_exact"] += r["count"] == r["grep_count"]
        for w in run["wsym"]:
            c["ws_n"] += 1
            c["ws_hit"] += bool(w["hit"])
        for f in run["precision"]:
            if f["timeout"]:
                continue
            c["files"] += 1
            c["lines"] += f["lines"]
            c["false_errors"] += f["errors"]
            c["files_with_errors"] += f["errors"] > 0
        for s in run["seeds"]:
            c["seed_n"] += 1
            c["seed_ok"] += bool(s["detected"])
            c["seed_span"] += bool(s["detected_at_rustc_span"])
    out = {}
    for kind, xs in lat.items():
        out[f"{kind}_p50_ms"] = None if not xs else round(quantile(xs, 0.5), 1)
        out[f"{kind}_p95_ms"] = None if not xs else round(quantile(xs, 0.95), 1)
        out[f"{kind}_max_ms"] = None if not xs else round(max(xs), 1)
        out[f"{kind}_n"] = len(xs)
    out.update({
        "request_errors": c["errors"],
        "completion_recall_pct": pct(c["comp_hit"], c["comp_n"]),
        "completion_top1_pct": pct(c["top1"], c["comp_n"]),
        "completion_top5_pct": pct(c["top5"], c["comp_n"]),
        "completion_mrr": None if not c["comp_n"] else round(c["rr"] / c["comp_n"], 3),
        "completion_n": c["comp_n"],
        "goto_present_pct": pct(c["goto"], c["pos_n"]),
        "goto_accuracy_pct": pct(c["truth_ok"], c["truth_n"]),
        "goto_truth_n": c["truth_n"],
        "hover_type_pct": pct(c["hover_type"], c["pos_n"]),
        "signature_present_pct": pct(c["sig_ok"], c["sig_n"]),
        "references_recall_pct": None if not c["ref_n"] else round(100 * c["ref_recall"] / c["ref_n"], 1),
        "references_exact_pct": pct(c["ref_exact"], c["ref_n"]),
        "references_n": c["ref_n"],
        "workspace_symbol_hit_pct": pct(c["ws_hit"], c["ws_n"]),
        "false_errors": c["false_errors"],
        "precision_lines": c["lines"],
        "false_errors_per_kloc": None if not c["lines"] else round(1000 * c["false_errors"] / c["lines"], 2),
        "files_with_false_errors_pct": pct(c["files_with_errors"], c["files"]),
        "seeded_recall_pct": pct(c["seed_ok"], c["seed_n"]),
        "seeded_rustc_span_pct": pct(c["seed_span"], c["seed_n"]),
        "seeded_n": c["seed_n"],
        "crashed": c["crashed"],
        "panics": c["panics"],
    })
    return out


def pair_metrics(pairs):
    """Agreement between the two servers (no winner)."""
    agree = both = ref_agree = ref_both = 0
    seeds = {}
    for plan, runs in pairs:
        if not all(s in runs for s in SERVERS):
            continue
        ra = {(p["file"], p["line"], p["col16"]): p for p in runs["ra"]["positions"]}
        for p in runs["rover"]["positions"]:
            q = ra.get((p["file"], p["line"], p["col16"]))
            a, b = (p.get("definition") or []), (q.get("definition") or []) if q else []
            if a and b:
                both += 1
                agree += any(x["path"] == y["path"] and x["line"] == y["line"] for x in a for y in b)
        for r, q in zip(runs["rover"]["refs"], runs["ra"]["refs"]):
            if r.get("count") is not None and q.get("count") is not None:
                ref_both += 1
                ref_agree += r["count"] == q["count"]
        for r, q in zip(runs["rover"]["seeds"], runs["ra"]["seeds"]):
            row = seeds.setdefault(r["kind"], {"n": 0, "rover": 0, "ra": 0})
            row["n"] += 1
            row["rover"] += bool(r["detected"])
            row["ra"] += bool(q["detected"])
    return {
        "goto_agreement_pct": pct(agree, both),
        "goto_both_answer": both,
        "references_count_agreement_pct": pct(ref_agree, ref_both),
        "references_both_answer": ref_both,
        "seeded_by_kind": seeds,
    }


def winner(key, rover, ra):
    if rover is None or ra is None:
        return "n/a" if rover is None and ra is None else ("ra" if rover is None else "rover")
    _, _, better, tolerance = METRICS[key]
    relative = METRICS[key][1] not in ("%", "")
    if abs(rover - ra) <= tolerance or relative and abs(rover - ra) <= 0.05 * max(abs(rover), abs(ra)):
        return "tie"
    lower = rover < ra
    return "rover" if lower == (better == "lower") else "ra"


def geomean(xs):
    xs = [x for x in xs if x is not None]
    if not xs:
        return None
    if min(xs) <= 0:
        return round(sum(xs) / len(xs), 2)
    return round(math.exp(sum(math.log(x) for x in xs) / len(xs)), 2)


def load(runs_dir):
    pairs = {}
    for fname in sorted(os.listdir(runs_dir)):
        if fname.endswith(".plan.json"):
            name = fname[: -len(".plan.json")]
            with open(os.path.join(runs_dir, fname)) as f:
                plan = json.load(f)
            runs = {}
            for server in SERVERS:
                path = os.path.join(runs_dir, f"{name}.{server}.json")
                if os.path.exists(path):
                    with open(path) as f:
                        runs[server] = json.load(f)
            if len(runs) == len(SERVERS):
                pairs[name] = (plan, runs)
    return pairs


def build(pairs, order):
    names = [n for n in order if n in pairs] if order else sorted(pairs)
    projects = {}
    for name in names:
        plan, runs = pairs[name]
        entry = {}
        for server in SERVERS:
            entry[server] = dict(project_scalars(runs[server]), **pooled_metrics([(plan, runs)], server))
        entry["winner"] = {k: winner(k, entry["rover"].get(k), entry["ra"].get(k)) for k in METRICS}
        entry["agreement"] = pair_metrics([(plan, runs)])
        projects[name] = entry
    aggregate = {}
    for server in SERVERS:
        row = pooled_metrics([pairs[n] for n in names], server)
        for key in GEOMEAN | MEAN:
            values = [projects[n][server][key] for n in names]
            values = [v for v in values if v is not None]
            row[key] = geomean(values) if key in GEOMEAN else (round(sum(values) / len(values)) if values else None)
        aggregate[server] = row
    aggregate["winner"] = {k: winner(k, aggregate["rover"].get(k), aggregate["ra"].get(k)) for k in METRICS}
    aggregate["agreement"] = pair_metrics([pairs[n] for n in names])
    return names, projects, aggregate


def fmt(value, unit=""):
    if value is None:
        return "–"
    if isinstance(value, bool):
        return "yes" if value else "no"
    if isinstance(value, float):
        if unit == "ms" and value >= 100 or unit in ("MiB",) or abs(value) >= 1000:
            text = f"{value:,.0f}"
        elif unit == "s" or unit == "%" or unit == "ms":
            text = f"{value:,.1f}" if abs(value) >= 10 or unit == "%" else f"{value:.2f}"
        else:
            text = f"{value:.2f}" if abs(value) < 10 else f"{value:.1f}"
    else:
        text = f"{value:,}"
    return text + ("%" if unit == "%" else "")


def comparison(key, rover, ra):
    unit, better = METRICS[key][1], METRICS[key][2]
    if rover is None or ra is None:
        return "–"
    if unit in ("%",):
        return f"{rover - ra:+.1f} pts"
    if unit == "" or key == "edit_rss_growth_mib":
        return f"{rover - ra:+.2f}" if isinstance(rover, float) or isinstance(ra, float) else f"{rover - ra:+}"
    if ra == 0:
        return "–"
    return f"{rover / ra:.2f}×"


def losses(aggregate):
    out = []
    for key, (label, unit, better, _) in METRICS.items():
        if aggregate["winner"][key] != "ra":
            continue
        rover, ra = aggregate["rover"][key], aggregate["ra"][key]
        if rover is None:
            severity = math.inf
        elif unit == "%":
            severity = abs(rover - ra) / 10
        elif ra and rover and unit not in ("",):
            severity = max(rover / ra, ra / rover) - 1
        else:
            severity = abs((rover or 0) - (ra or 0))
        out.append({"metric": key, "label": label, "rover": rover, "ra": ra, "by": comparison(key, rover, ra),
                    "severity": round(severity, 2) if severity != math.inf else None})
    out.sort(key=lambda x: -(x["severity"] if x["severity"] is not None else 1e9))
    return out


def markdown(meta, names, projects, aggregate, loss):
    mark = {"rover": "**rover**", "ra": "RA", "tie": "tie", "n/a": "–"}
    short = {"rover": "R", "ra": "A", "tie": "=", "n/a": " "}
    lines = [
        f"# Scoreboard: rover-lsp vs rust-analyzer ({meta['date']}, {meta['mode']})",
        "",
        f"rover-lsp `{meta['rover_commit']}` (release) vs `{meta['ra_version']}`; projects: {', '.join(names)}; "
        f"machine: {meta['machine']}. Generated by `rover/tools/bench/scoreboard.sh`.",
        "",
    ]
    counts = {w: sum(1 for k in METRICS if aggregate["winner"][k] == w) for w in ("rover", "ra", "tie", "n/a")}
    lines += [f"Aggregate wins: rover {counts['rover']}, rust-analyzer {counts['ra']}, ties {counts['tie']}.", ""]
    for title, keys in CATEGORIES:
        lines += [f"## {title} (all projects)", "", "| Metric | rover | rust-analyzer | rover vs RA | winner |",
                  "|---|---:|---:|---:|---|"]
        for key in keys:
            label, unit = METRICS[key][0], METRICS[key][1]
            r, a = aggregate["rover"].get(key), aggregate["ra"].get(key)
            suffix = f" ({unit})" if unit not in ("", "%") else ""
            lines.append(f"| {label}{suffix} | {fmt(r, unit)} | {fmt(a, unit)} | {comparison(key, r, a)} | {mark[aggregate['winner'][key]]} |")
        lines.append("")
    agreement = aggregate["agreement"]
    lines += [
        "Agreement (no winner): go-to-definition targets agree on "
        f"{fmt(agreement['goto_agreement_pct'], '%')} of {agreement['goto_both_answer']} positions both answer; "
        f"reference counts agree on {fmt(agreement['references_count_agreement_pct'], '%')} of "
        f"{agreement['references_both_answer']} symbols. Seeded errors by kind (rover / RA of n): "
        + ", ".join(f"{k} {v['rover']}/{v['ra']} of {v['n']}" for k, v in agreement["seeded_by_kind"].items())
        + ".",
        "",
        "Startup and memory aggregates are geometric means over projects (RSS growth: arithmetic mean); latency "
        "percentiles and quality rates pool all samples.",
        "",
        "## Per project (rover / rust-analyzer, winner: R rover, A rust-analyzer, = tie)",
        "",
        "| Metric | " + " | ".join(names) + " |",
        "|---|" + "---|" * len(names),
    ]
    for _, keys in CATEGORIES:
        for key in keys:
            label, unit = METRICS[key][0], METRICS[key][1]
            cells = []
            for name in names:
                p = projects[name]
                cells.append(f"{fmt(p['rover'].get(key), unit)} / {fmt(p['ra'].get(key), unit)} {short[p['winner'][key]]}")
            suffix = f" ({unit})" if unit not in ("", "%") else ""
            lines.append(f"| {label}{suffix} | " + " | ".join(cells) + " |")
    lines += ["", "## Where rover loses (aggregate, worst first)", ""]
    for item in loss:
        unit = METRICS[item["metric"]][1]
        lines.append(f"- {item['label']}: rover {fmt(item['rover'], unit)} vs {fmt(item['ra'], unit)} ({item['by']})")
    return "\n".join(lines) + "\n"


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--runs", required=True)
    parser.add_argument("--meta", required=True)
    parser.add_argument("--json", required=True)
    parser.add_argument("--markdown", required=True)
    args = parser.parse_args()
    with open(args.meta) as f:
        meta = json.load(f)
    pairs = load(args.runs)
    names, projects, aggregate = build(pairs, meta.get("projects", []))
    loss = losses(aggregate)
    result = {"meta": meta, "metrics": {k: {"label": v[0], "unit": v[1], "better": v[2]} for k, v in METRICS.items()},
              "aggregate": aggregate, "projects": projects, "rover_loses": loss}
    with open(args.json, "w") as f:
        json.dump(result, f, indent=1)
    with open(args.markdown, "w") as f:
        f.write(markdown(meta, names, projects, aggregate, loss))
    print(f"{args.json}\n{args.markdown}")


if __name__ == "__main__":
    main()
