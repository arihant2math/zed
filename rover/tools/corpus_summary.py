#!/usr/bin/env python3
"""Summarizes a corpus report written by rover/tools/corpus.sh.

Usage: corpus_summary.py REPORT [--areas] [--failures N]

Prints the outcomes per top-level area (and per sub-area with --areas), and the most frequent
failure, panic and unsupported messages, normalized into categories.
"""

import argparse
import collections
import json
import re

OUTCOMES = ["pass", "fail", "panic", "timeout", "unsupported", "ignored"]


def area(kotlin, depth):
    """The area of a Kotlin test file: `ide`, `lang`, ... below `org/rust`, or the source root of
    sub-plugins and the slow and performance tests."""
    parts = kotlin.split("/")
    if parts[0] != "src":
        return parts[0]
    rest = parts[parts.index("kotlin") + 1 :]
    if rest[:2] != ["org", "rust"]:
        return rest[1]
    rest = rest[2:-1]
    if rest[:2] == ["lang", "core"]:
        rest = ["lang/core"] + rest[2:]
    return "/".join(rest[:depth]) or "(root)"


def category(message):
    """A failure message reduced to its kind: the first line without code, numbers and names."""
    line = message.strip().splitlines()[0] if message.strip() else "(no message)"
    line = re.sub(r"`[^`]*`", "`_`", line)
    line = re.sub(r"\"[^\"]*\"", '"_"', line)
    line = re.sub(r"\b\d+\b", "N", line)
    line = re.sub(r"(panicked at [^:]+):N:N", r"\1", line)
    return line[:140]


def table(rows, title):
    width = max([len(title)] + [len(name) for name in rows]) + 2
    header = title.ljust(width) + "".join(f"{it:>12}" for it in OUTCOMES) + f"{'total':>9}"
    print(header)
    print("-" * len(header))
    totals = collections.Counter()
    for name in sorted(rows):
        counts = rows[name]
        totals.update(counts)
        print(
            name.ljust(width)
            + "".join(f"{counts.get(it, 0):>12}" for it in OUTCOMES)
            + f"{sum(counts.values()):>9}"
        )
    print("-" * len(header))
    print(
        "total".ljust(width)
        + "".join(f"{totals.get(it, 0):>12}" for it in OUTCOMES)
        + f"{sum(totals.values()):>9}"
    )
    print()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("report")
    parser.add_argument("--areas", action="store_true", help="also show sub-areas")
    parser.add_argument("--failures", type=int, default=15, help="categories per outcome")
    args = parser.parse_args()

    entries = [json.loads(line) for line in open(args.report) if line.strip()]
    top = collections.defaultdict(collections.Counter)
    sub = collections.defaultdict(collections.Counter)
    for entry in entries:
        top[area(entry["kotlin"], 1)][entry["outcome"]] += 1
        sub[area(entry["kotlin"], 2)][entry["outcome"]] += 1
    table(top, "area")
    if args.areas:
        table(sub, "sub-area")

    for outcome in ["fail", "panic", "timeout", "unsupported"]:
        messages = collections.Counter(
            category(entry["message"]) for entry in entries if entry["outcome"] == outcome
        )
        if not messages:
            continue
        print(f"top {outcome} categories:")
        for message, count in messages.most_common(args.failures):
            print(f"{count:>7}  {message}")
        print()


if __name__ == "__main__":
    main()
