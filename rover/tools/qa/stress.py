#!/usr/bin/env python3
"""Edit-loop stress test of a language server on a real project.

Usage: stress.py --server rover|ra --binary PATH (--plan PLAN.json | --project DIR --entry FILE --open F1,F2)
                 --out OUT.json --log-dir DIR [--files 6] [--rounds 4] [--edits 25] [--seed 0]

Uses a `bench.py prepare` plan (project, entry, open files), or the same given directly. After the
project is loaded:

1. Opens up to `--files` source files of the plan and records their diagnostics (the baseline).
2. `--rounds` times, for every one of those files: applies `--edits` random small edits (inserting
   characters such as `{`, `"`, `;`, newlines or identifiers, deleting 1-5 characters), with random
   hover, completion, semantic tokens, inlay hints and document symbol requests and diagnostics waits in
   between, then undoes all of them in reverse order. The diagnostics of the restored text must equal the
   baseline ("stale" otherwise). The RSS of the server tree is sampled after every round.
3. File operations next to the entry file (written to disk, announced with `workspace/didChangeWatchedFiles`
   and `workspace/did{Create,Rename,Delete}Files`): create `q4_stress_a.rs` and declare it in the entry
   file, rename it to `q4_stress_b.rs`, delete it; diagnostics must follow each step.
4. A Cargo.toml feature change in the entry's package: a probe file whose `Q4` constant is `&str` unless
   the feature `q4probe` is on, used as `u32` (one type error); enabling `q4probe` by default must remove
   the error, reverting the manifest must bring it back.

Every file of the project touched on disk is restored at the end. Reports request errors, timeouts,
requests slower than 1 s, panics, stale diagnostics, file-operation and feature-change results, RSS.
"""

import argparse
import json
import os
import random
import re
import sys
import time

sys.dont_write_bytecode = True
here = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, here)
sys.path.insert(0, os.path.join(here, "..", "bench"))
from bench import BenchSession, count_panics, full_range  # noqa: E402
from lsp_client import path_to_uri  # noqa: E402

SLOW_S = 1.0
INSERTS = ["x", "x", "_", "1", " ", ";", ".", ",", ":", "::", "(", ")", "{", "}", "[", "]", "<", ">", "&", "#",
           "\"", "'", "\n", "\n    ", "let ", "fn ", "self.", "Self::", "mut ", "?", "!", "=", "|", "//", "/*"]


def diag_key(diags):
    return sorted(
        (d["range"]["start"]["line"], d["range"]["start"]["character"], d["range"]["end"]["line"],
         d["range"]["end"]["character"], d.get("severity", 1), str(d.get("code")), d["message"])
        for d in diags or []
    )


def errors_of(diags):
    return [d for d in diags or [] if d.get("severity", 1) == 1]


def package_manifest(project, path):
    d = os.path.dirname(path)
    while d.startswith(project):
        manifest = os.path.join(d, "Cargo.toml")
        if os.path.exists(manifest):
            with open(manifest) as f:
                if re.search(r"^\[package\]", f.read(), re.M):
                    return manifest
        d = os.path.dirname(d)
    return None


def with_probe_feature(manifest_text, default_on):
    """The manifest with a `q4probe` feature, enabled by default if `default_on`."""
    lines = manifest_text.split("\n")
    header = next((i for i, l in enumerate(lines) if l.strip() == "[features]"), None)
    if header is None:
        lines += ["", "[features]"]
        header = len(lines) - 1
    lines.insert(header + 1, "q4probe = []")
    if default_on:
        end = next((i for i in range(header + 2, len(lines)) if lines[i].startswith("[")), len(lines))
        default = next((i for i in range(header + 2, end) if re.match(r"\s*default\s*=\s*\[", lines[i])), None)
        if default is None:
            lines.insert(header + 1, 'default = ["q4probe"]')
        else:
            lines[default] = re.sub(r"\[", '["q4probe", ', lines[default], count=1)
    return "\n".join(lines)


class Stress:
    def __init__(self, args):
        if args.plan:
            with open(args.plan) as f:
                self.plan = json.load(f)
        else:
            project = os.path.realpath(args.project)
            self.plan = {"project": project, "name": os.path.basename(project), "entry": args.entry,
                         "open_files": args.open.split(",")}
        self.args = args
        self.project = self.plan["project"]
        self.rng = random.Random(args.seed)
        target_dir = os.path.join(os.path.dirname(self.project), "target-" + self.plan["name"])
        self.s = BenchSession(args.server, self.project, args.binary, args.log_dir, self.plan["name"] + ".stress",
                              target_dir)
        self.s.extra_workspace_caps = {
            "didChangeWatchedFiles": {"dynamicRegistration": True},
            "fileOperations": {"didCreate": True, "didRename": True, "didDelete": True},
        }
        self.out = {"server": args.server, "project": self.plan["name"], "requests": 0, "request_errors": [],
                    "slow": [], "stale": [], "diag_timeouts": [], "rss_kb": [], "file_ops": [], "feature": [], "edit_log": []}
        self.texts = {}
        self.restore = {}

    def log(self, msg):
        print(f"[{self.plan['name']}/{self.args.server} {time.monotonic() - self.s.t0:6.1f}s] {msg}", file=sys.stderr,
              flush=True)

    def abspath(self, rel):
        return os.path.realpath(os.path.join(self.project, rel))

    def rel(self, path):
        return os.path.relpath(path, self.project)

    # Documents.

    def open(self, path):
        version = self.s.open(path)
        self.texts[path] = self.s.texts[path]
        return version

    def diagnostics(self, path, settle=0.5, what="diagnostics"):
        latency, diags = self.s.diagnostics_of(path, self.s.versions[path], timeout=self.args.diag_timeout, settle=settle)
        if latency is None:
            self.out["diag_timeouts"].append({"at": self.rel(path), "version": self.s.versions[path], "what": what})
        elif latency > SLOW_S:
            self.out["slow"].append({"kind": what, "at": self.rel(path), "ms": round(latency * 1000)})
        return diags

    def latest(self, path):
        """The newest diagnostics of `path` without waiting for a new version."""
        if self.s.pull:
            _, result, _ = self.s.request("textDocument/diagnostic", {"textDocument": {"uri": path_to_uri(path)}}, 30)
            return (result or {}).get("items")
        published = self.s.diagnostics.get(path) or []
        return published[-1][2] if published else None

    def settled(self, path, expect, timeout):
        """Polls the diagnostics of `path` until `expect(diags)` holds; (seconds, diagnostics)."""
        start = time.monotonic()
        diags = self.diagnostics(path, settle=0.5)
        while not expect(diags) and time.monotonic() - start < timeout and not self.s.client.closed:
            self.s.pump(0.5)
            diags = self.latest(path)
        return (round(time.monotonic() - start, 2) if expect(diags) else None), diags

    def replace(self, path, start, end, new_text):
        """Applies an edit given as (offset, offset) on the tracked text and sends it."""
        text = self.texts[path]
        start_pos, end_pos = self.position(text, start), self.position(text, end)
        self.s.change(path, start_pos, end_pos, new_text)
        self.out["edit_log"].append([self.rel(path), start_pos["line"], start_pos["character"], end_pos["line"],
                                     end_pos["character"], new_text, text[start:end]])
        self.texts[path] = text[:start] + new_text + text[end:]

    @staticmethod
    def position(text, offset):
        line = text.count("\n", 0, offset)
        line_start = text.rfind("\n", 0, offset) + 1
        return {"line": line, "character": len(text[line_start:offset].encode("utf-16-le")) // 2}

    def request(self, kind, method, params):
        self.out["requests"] += 1
        latency, _, error = self.s.request(method, params, self.args.request_timeout)
        uri = params.get("textDocument", {}).get("uri", "")
        pos = params.get("position")
        at = os.path.basename(uri) + (f":{pos['line'] + 1}:{pos['character'] + 1}" if pos else "")
        if error:
            self.out["request_errors"].append({"kind": kind, "at": at, "error": error})
        elif latency > SLOW_S:
            self.out["slow"].append({"kind": kind, "at": at, "ms": round(latency * 1000)})

    def random_request(self, path, offset):
        doc = {"uri": path_to_uri(path)}
        pos = self.position(self.texts[path], offset)
        kind = self.rng.choice(["hover", "completion", "completion", "semantic_tokens", "inlay_hints", "document_symbol",
                                "definition"])
        if kind == "hover":
            self.request(kind, "textDocument/hover", {"textDocument": doc, "position": pos})
        elif kind == "definition":
            self.request(kind, "textDocument/definition", {"textDocument": doc, "position": pos})
        elif kind == "completion":
            self.request(kind, "textDocument/completion",
                         {"textDocument": doc, "position": pos, "context": {"triggerKind": 1}})
        elif kind == "semantic_tokens":
            self.request(kind, "textDocument/semanticTokens/full", {"textDocument": doc})
        elif kind == "inlay_hints":
            self.request(kind, "textDocument/inlayHint", {"textDocument": doc, "range": full_range(self.texts[path])})
        else:
            self.request(kind, "textDocument/documentSymbol", {"textDocument": doc})

    # Steps.

    def edit_rounds(self, files, baseline):
        for round_ in range(self.args.rounds):
            for path in files:
                undo = []
                for _ in range(self.args.edits):
                    text = self.texts[path]
                    lines = [m.start() for m in re.finditer(r"^[ -~]*\S[ -~]*$", text, re.M)]
                    if not lines:
                        break
                    line_start = self.rng.choice(lines)
                    line_end = text.find("\n", line_start)
                    line_end = len(text) if line_end < 0 else line_end
                    at = self.rng.randint(line_start, line_end)
                    if self.rng.random() < 0.65 or at == line_end:
                        new = self.rng.choice(INSERTS)
                        self.replace(path, at, at, new)
                        undo.append((at, at + len(new), ""))
                    else:
                        end = min(line_end, at + self.rng.randint(1, 5))
                        old = text[at:end]
                        self.replace(path, at, end, "")
                        undo.append((at, at, old))
                    if self.rng.random() < 0.3:
                        self.random_request(path, at)
                    if self.rng.random() < 0.15:
                        self.diagnostics(path, settle=0.1, what="edit_diagnostics")
                    self.s.pump(0)
                for start, end, old in reversed(undo):
                    self.replace(path, start, end, old)
                assert self.texts[path] == self.s.texts[path], "undo did not restore the text"
                self.check_stale(path, baseline[path], f"round {round_ + 1}")
            self.s.pump(1)
            self.out["rss_kb"].append(self.s.rss_kb())
            self.log(f"round {round_ + 1}: rss {self.out['rss_kb'][-1] // 1024} MiB, {len(self.out['stale'])} stale")

    def check_stale(self, path, expected, when):
        took, diags = self.settled(path, lambda d: d is not None and diag_key(d) == expected, self.args.stale_timeout)
        if took is None:
            now = diag_key(diags)
            self.out["stale"].append({
                "at": self.rel(path), "when": when,
                "extra": [d[6][:140] + f" @{d[0] + 1}" for d in now if d not in expected][:5],
                "missing": [d[6][:140] + f" @{d[0] + 1}" for d in expected if d not in now][:5],
            })

    def write(self, path, text):
        if path not in self.restore:
            self.restore[path] = open(path).read() if os.path.exists(path) else None
        with open(path, "w") as f:
            f.write(text)

    def watched(self, *changes):
        self.s.client.notify("workspace/didChangeWatchedFiles",
                             {"changes": [{"uri": path_to_uri(p), "type": t} for p, t in changes]})

    def step(self, name, ok, took=None, **extra):
        self.out["file_ops"].append(dict({"step": name, "ok": ok, "s": took}, **extra))
        self.log(f"{name}: {'ok' if ok else 'FAILED'} {extra if not ok else ''}")

    def file_ops(self, entry):
        folder = os.path.dirname(entry)
        a, b = os.path.join(folder, "q4_stress_a.rs"), os.path.join(folder, "q4_stress_b.rs")
        body = "pub fn q4_stress_fn() -> u32 {\n    q4_helper() + 1\n}\n\nfn q4_helper() -> u32 {\n    41\n}\n"
        root_errors = lambda d: [e["message"] for e in errors_of(d) if "q4" in e["message"]]  # noqa: E731
        base = diag_key(self.latest(entry))

        # Create.
        self.write(a, body)
        self.watched((a, 1))
        self.s.client.notify("workspace/didCreateFiles", {"files": [{"uri": path_to_uri(a)}]})
        decl = "\nmod q4_stress_a;\n#[allow(dead_code)]\nfn q4_stress_use() -> u32 {\n    q4_stress_a::q4_stress_fn()\n}\n"
        end = len(self.texts[entry])
        self.replace(entry, end, end, decl)
        self.write(entry, self.texts[entry])
        self.s.client.notify("textDocument/didSave", {"textDocument": {"uri": path_to_uri(entry)}})
        took, diags = self.settled(entry, lambda d: d is not None and not root_errors(d), 20)
        self.step("create: root resolves the new module", took is not None, took, errors=root_errors(diags))
        self.open(a)
        took, diags = self.settled(a, lambda d: d is not None and not errors_of(d), 20)
        self.step("create: new file is error-free", took is not None, took,
                  errors=[e["message"] for e in errors_of(diags)][:5])
        self.s.close(a)

        # Rename.
        os.rename(a, b)
        self.restore.setdefault(b, None)
        self.watched((a, 3), (b, 1))
        self.s.client.notify("workspace/didRenameFiles", {"files": [{"oldUri": path_to_uri(a), "newUri": path_to_uri(b)}]})
        took, diags = self.settled(entry, lambda d: d is not None and root_errors(d), 20)
        self.step("rename: stale `mod q4_stress_a` is reported", took is not None, took)
        text = self.texts[entry]
        start = text.index("q4_stress_a")
        self.replace(entry, start, start + len("q4_stress_a"), "q4_stress_b")
        start = self.texts[entry].index("q4_stress_a")
        self.replace(entry, start, start + len("q4_stress_a"), "q4_stress_b")
        self.write(entry, self.texts[entry])
        took, diags = self.settled(entry, lambda d: d is not None and not root_errors(d), 20)
        self.step("rename: root resolves the renamed module", took is not None, took, errors=root_errors(diags))

        # Delete.
        os.remove(b)
        self.watched((b, 3))
        self.s.client.notify("workspace/didDeleteFiles", {"files": [{"uri": path_to_uri(b)}]})
        took, diags = self.settled(entry, lambda d: d is not None and root_errors(d), 20)
        self.step("delete: missing module file is reported", took is not None, took)
        start = self.texts[entry].index(decl.replace("q4_stress_a", "q4_stress_b"))
        self.replace(entry, start, start + len(decl), "")
        self.write(entry, self.texts[entry])
        took, diags = self.settled(entry, lambda d: d is not None and diag_key(d) == base, 20)
        self.step("delete: root diagnostics back to the baseline", took is not None, took,
                  errors=[e["message"][:120] for e in errors_of(diags)][:5])

    def feature_change(self, entry):
        manifest = package_manifest(self.project, entry)
        if manifest is None:
            self.out["feature"].append({"step": "no package manifest", "ok": False})
            return
        original = open(manifest).read()
        probe = os.path.join(os.path.dirname(entry), "q4_probe.rs")
        self.write(probe, '#[cfg(feature = "q4probe")]\npub const Q4: u32 = 1;\n#[cfg(not(feature = "q4probe"))]\n'
                          'pub const Q4: &str = "off";\n\npub fn q4_probe() -> u32 {\n    Q4\n}\n')
        self.watched((probe, 1))
        decl = "\n#[allow(dead_code)]\nmod q4_probe;\n"
        end = len(self.texts[entry])
        self.replace(entry, end, end, decl)
        self.write(entry, self.texts[entry])
        self.write(manifest, with_probe_feature(original, False))
        self.watched((manifest, 2))
        self.open(probe)
        has_error = lambda d: d is not None and len(errors_of(d)) == 1  # noqa: E731
        no_error = lambda d: d is not None and not errors_of(d)  # noqa: E731
        for name, text, expect in [
            ("feature off: the type error is reported", None, has_error),
            ("Cargo.toml enables the feature: the error disappears", with_probe_feature(original, True), no_error),
            ("Cargo.toml reverted: the error is back", with_probe_feature(original, False), has_error),
        ]:
            if text is not None:
                self.write(manifest, text)
                self.watched((manifest, 2))
            took, diags = self.settled(probe, expect, self.args.reload_timeout)
            self.out["feature"].append({"step": name, "ok": took is not None, "s": took,
                                        "errors": [e["message"][:120] for e in errors_of(diags)][:3]})
            self.log(f"{name}: {'ok' if took is not None else 'FAILED'} ({took} s)")
        self.s.close(probe)

    def restore_files(self):
        for path, text in self.restore.items():
            if text is None:
                if os.path.exists(path):
                    os.remove(path)
            else:
                with open(path, "w") as f:
                    f.write(text)

    def run(self):
        a, s = self.args, self.s
        try:
            s.initialize({"checkOnSave": False} if a.server == "ra" else {})
            entry = self.abspath(self.plan["entry"])
            self.open(entry)
            s.pump(a.ready_timeout, lambda: s.ready_at is not None)
            self.out["ready_s"] = s.elapsed(s.ready_at) if s.ready_at else None
            self.diagnostics(entry, settle=2.0)
            src = [f for f in self.plan["open_files"] if "/tests/" not in "/" + f and "/benches/" not in "/" + f]
            files = [self.abspath(f) for f in sorted(src, key=lambda f: -os.path.getsize(self.abspath(f)))
                     [: a.files]]
            baseline = {}
            for path in files:
                self.open(path)
                baseline[path] = diag_key(self.diagnostics(path, settle=1.0, what="open_diagnostics"))
            s.pump(2)
            self.out["files"] = [self.rel(p) for p in files]
            self.out["rss_kb"].append(s.rss_kb())
            self.log(f"loaded, {len(files)} files open, rss {self.out['rss_kb'][-1] // 1024} MiB")
            self.edit_rounds(files, baseline)
            for path in files:
                s.close(path)
            self.file_ops(entry)
            self.feature_change(entry)
            self.out["rss_kb"].append(s.rss_kb())
        finally:
            self.restore_files()
            self.out["peak_rss_kb"] = s.tree_peak_kb
            self.out["crashed"] = s.client.closed
            s.client.shutdown()
            self.out["panics"] = count_panics(s.stderr_path)
            self.out["wall_s"] = round(time.monotonic() - s.t0, 1)
            with open(a.out, "w") as f:
                json.dump(self.out, f, indent=1)
            self.log(f"done: {self.out['panics']} panics, {len(self.out['stale'])} stale, "
                     f"{len(self.out['request_errors'])} request errors, {len(self.out['slow'])} slow")


def main():
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--server", choices=["rover", "ra"], required=True)
    parser.add_argument("--binary", required=True)
    parser.add_argument("--plan")
    parser.add_argument("--project")
    parser.add_argument("--entry", help="crate root, relative to the project")
    parser.add_argument("--open", help="comma-separated files to edit, relative to the project")
    parser.add_argument("--out", required=True)
    parser.add_argument("--log-dir", required=True)
    parser.add_argument("--files", type=int, default=6)
    parser.add_argument("--rounds", type=int, default=4)
    parser.add_argument("--edits", type=int, default=25)
    parser.add_argument("--seed", type=int, default=0)
    parser.add_argument("--ready-timeout", type=float, default=600)
    parser.add_argument("--diag-timeout", type=float, default=30)
    parser.add_argument("--request-timeout", type=float, default=30)
    parser.add_argument("--stale-timeout", type=float, default=10)
    parser.add_argument("--reload-timeout", type=float, default=90)
    args = parser.parse_args()
    if not args.plan and not (args.project and args.entry and args.open):
        parser.error("either --plan or --project, --entry and --open are required")
    os.makedirs(args.log_dir, exist_ok=True)
    Stress(args).run()


if __name__ == "__main__":
    main()
