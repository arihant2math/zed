#!/usr/bin/env python3
"""Summarizes the completion latency and memory of `qa.py run --server rover` results.

Usage: latency.py DIR [RA_DIR]

Reads DIR/*.rover.json and prints per project the positions, the completion hit rate, the median,
p95 and maximum completion latency, the peak RSS, the RSS after the diagnostics pass and at
ready, then the aggregate latency over all projects and per category. Positions that
rust-analyzer resolves to themselves (binding sites, read from RA_DIR/*.ra.json, by default
DIR) are excluded, like in `qa.py report`.
"""

import glob
import json
import os
import sys


def quantile(xs, q):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, int(len(xs) * q))] if xs else None


def binding_sites(ra_dir, name):
    path = os.path.join(ra_dir, f"{name}.ra.json")
    if not os.path.exists(path):
        return set()
    with open(path) as f:
        ra = json.load(f)
    root = ra["project_root"]
    return {
        (p["file"], p["line"], p["col16"])
        for p in ra["positions"]
        if any(
            d["path"] == os.path.join(root, p["file"]) and d["line"] == p["line"]
            for d in p.get("definition") or []
        )
    }


def main():
    out_dir = sys.argv[1]
    ra_dir = sys.argv[2] if len(sys.argv) > 2 else out_dir
    all_latencies, all_hits, categories = [], [], {}
    print(f"{'project':14} {'n':>3} {'hit%':>5} {'med':>5} {'p95':>5} {'max':>6} {'peakMiB':>7} {'diagMiB':>7} {'readyMiB':>8}")
    for path in sorted(glob.glob(os.path.join(out_dir, "*.rover.json"))):
        with open(path) as f:
            result = json.load(f)
        name = os.path.basename(path)[: -len(".rover.json")]
        bindings = binding_sites(ra_dir, name)
        positions = [p for p in result["positions"] if (p["file"], p["line"], p["col16"]) not in bindings]
        latencies = [1000 * p["completion_s"] for p in positions if "completion_s" in p]
        hits = [bool(p.get("completion_hit")) for p in positions]
        all_latencies += latencies
        all_hits += hits
        for p in positions:
            if "completion_s" in p:
                categories.setdefault(p["category"], []).append(1000 * p["completion_s"])
        print(
            f"{name:14} {len(positions):3} {100 * sum(hits) / len(hits):5.1f}"
            f" {quantile(latencies, 0.5):5.0f} {quantile(latencies, 0.95):5.0f} {max(latencies):6.0f}"
            f" {result['peak_rss_kb'] // 1024:7} {(result.get('rss_after_diagnostics_kb') or 0) // 1024:7}"
            f" {(result.get('rss_at_ready_kb') or 0) // 1024:8}"
        )
    over = sum(1 for x in all_latencies if x > 1000)
    print(
        f"{'ALL':14} {len(all_hits):3} {100 * sum(all_hits) / len(all_hits):5.1f}"
        f" {quantile(all_latencies, 0.5):5.0f} {quantile(all_latencies, 0.95):5.0f} {max(all_latencies):6.0f}"
        f"  >1s: {over}  failed: {len(all_hits) - len(all_latencies)}"
    )
    for category, latencies in sorted(categories.items()):
        print(
            f"  {category:8} med {quantile(latencies, 0.5):5.0f} p90 {quantile(latencies, 0.9):5.0f}"
            f" p95 {quantile(latencies, 0.95):5.0f} max {max(latencies):6.0f}"
        )


if __name__ == "__main__":
    main()
