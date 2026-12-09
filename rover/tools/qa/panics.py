#!/usr/bin/env python3
"""Groups the panics in rover-lsp stderr logs (run with RUST_BACKTRACE=1) by signature.

Usage: panics.py LOG_DIR

The signature is the panic location plus the first frames below the panic machinery. Each
group prints its count, the projects it occurred in, a sample message and one backtrace.
"""

import collections
import os
import re
import sys

PANIC_RE = re.compile(r"^thread '([^']*)' \(\d+\) panicked at (\S+):$")
FRAME_RE = re.compile(r"^\s+\d+: (.*)$")
SKIP_FRAMES = ("__rustc::", "core::panicking", "std::panicking", "core::option::expect_failed",
               "core::result::unwrap_failed", "<core::option::Option", "<core::result::Result")


def short(frame):
    frame = re.sub(r"::<[^<>]*(?:<[^<>]*(?:<[^<>]*>[^<>]*)*>[^<>]*)*>", "", frame)
    return frame[:160]


def parse(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        lines = f.read().split("\n")
    i = 0
    while i < len(lines):
        m = PANIC_RE.match(lines[i])
        if not m:
            i += 1
            continue
        location = m.group(2)
        i += 1
        message = []
        while i < len(lines) and lines[i] != "stack backtrace:" and not PANIC_RE.match(lines[i]):
            if re.match(r"^\d{4}-\d\d-\d\dT", lines[i]):
                break
            message.append(lines[i])
            i += 1
        frames = []
        if i < len(lines) and lines[i] == "stack backtrace:":
            i += 1
            while i < len(lines) and (FRAME_RE.match(lines[i]) or lines[i].startswith("             at ")):
                fm = FRAME_RE.match(lines[i])
                if fm:
                    frames.append(fm.group(1))
                i += 1
        yield location, "\n".join(message).strip(), frames


def main():
    log_dir = sys.argv[1]
    groups = {}
    for fname in sorted(os.listdir(log_dir)):
        if not fname.endswith(".rover.stderr"):
            continue
        project = fname[: -len(".rover.stderr")]
        for location, message, frames in parse(os.path.join(log_dir, fname)):
            useful = [short(f) for f in frames if not f.startswith(SKIP_FRAMES)]
            key = (location, tuple(useful[:2]))
            g = groups.setdefault(key, {"count": 0, "projects": collections.Counter(), "message": message, "frames": useful})
            g["count"] += 1
            g["projects"][project] += 1
    for (location, top), g in sorted(groups.items(), key=lambda kv: -kv[1]["count"]):
        print(f"### {g['count']}x at {location} ({', '.join(f'{p}: {n}' for p, n in g['projects'].most_common())})")
        print(f"message: {g['message'][:300]}")
        for frame in g["frames"][:22]:
            print(f"    {frame}")
        print()


if __name__ == "__main__":
    main()
