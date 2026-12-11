#!/usr/bin/env python3
"""Compare two corpus reports (JSONL written by rover/tools/corpus.sh).

Usage: compare_reports.py NEW.jsonl [BASE.jsonl] [--only SUBSTR]

BASE defaults to the latest ~/port/reports/waveN.jsonl. Only tests present in NEW are compared,
so a filtered run can be checked against a full baseline. With --only, both sides are limited to
rows whose Kotlin path or class contains SUBSTR. Prints outcome counts on both sides, then every
test that left `pass` (regressions) and every test that reached `pass` (gains). Exits 1 if any
test regressed.
"""
import argparse
import collections
import glob
import json
import os
import re
import sys


def load(path):
    rows = {}
    with open(path) as f:
        for line in f:
            if line.strip():
                r = json.loads(line)
                rows[(r["kotlin"], r["method"])] = r
    return rows


def latest_wave():
    waves = glob.glob(os.path.expanduser("~/port/reports/wave*.jsonl"))
    if not waves:
        sys.exit("no ~/port/reports/wave*.jsonl baseline; pass BASE explicitly")
    return max(waves, key=lambda p: int(re.search(r"wave(\d+)", p).group(1)))


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("new")
    ap.add_argument("base", nargs="?")
    ap.add_argument("--only", default="")
    a = ap.parse_args()
    base_path = a.base or latest_wave()
    new, base = load(a.new), load(base_path)

    def keep(r):
        return not a.only or a.only in r["kotlin"] or a.only in r["class"]

    new = {k: r for k, r in new.items() if keep(r)}
    base = {k: r for k, r in base.items() if k in new}
    print(f"base: {base_path}")
    for name, rows in (("base", base), ("new", new)):
        print(f"{name:5} {dict(collections.Counter(r['outcome'] for r in rows.values()))}")
    missing = [k for k in new if k not in base]
    if missing:
        print(f"{len(missing)} tests are not in the base (new or renamed)")
    lost = sorted(k for k, r in new.items() if k in base and base[k]["outcome"] == "pass" and r["outcome"] != "pass")
    won = sorted(k for k, r in new.items() if k in base and base[k]["outcome"] != "pass" and r["outcome"] == "pass")
    print(f"\nregressions: {len(lost)}")
    for k in lost:
        r = new[k]
        print(f"- {r['class']} :: {r['method']}: {r['outcome']}: {r['message'][:200]!r}")
    print(f"\ngains: {len(won)}")
    for k in won:
        print(f"+ {new[k]['class']} :: {new[k]['method']}")
    sys.exit(1 if lost else 0)


if __name__ == "__main__":
    main()
