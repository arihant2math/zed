#!/usr/bin/env python3
"""Generates a crate where an edit inside an attribute-macro item rebuilds the crate's DefMaps.

Usage: generate.py OUT_DIR [--modules 160]

OUT_DIR gets a crate with `--modules` × 40 structs carrying an attribute proc macro (the identity
macro of `../u3/attr_macro`, standing in for typst's `#[ty]`/`#[elem]`/`#[func]`), and two files with
the same 30-line method: `src/plain_body.rs` (a plain `impl`) and `src/attr_body.rs` (the `impl` carries
`#[ty(scope)]`, like an `impl` under typst's `#[scope]` attribute). Edit the string literal in each:

    python3 rover/tools/qa/edit_latency.py --binary rover-lsp OUT_DIR src/plain_body.rs 37 23
    python3 rover/tools/qa/edit_latency.py --binary rover-lsp OUT_DIR src/attr_body.rs 38 23

Rover at 988254cd5f: 12 ms vs 134 ms (40 modules: 12 vs 40 ms), rust-analyzer 10 vs 11 ms. The
attribute case grows with the crate because every edit inside the macro input re-runs
`DefMapsBuilder::build` for the whole crate.
"""

import argparse
import os

HERE = os.path.dirname(os.path.abspath(__file__))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out")
    ap.add_argument("--modules", type=int, default=160)
    args = ap.parse_args()
    src = os.path.join(args.out, "src")
    os.makedirs(os.path.join(src, "generated"), exist_ok=True)
    attr = os.path.realpath(os.path.join(HERE, "..", "u3", "attr_macro"))
    with open(os.path.join(args.out, "Cargo.toml"), "w") as f:
        f.write('[workspace]\n\n[package]\nname = "rover-qa-u3-attr-edit"\nversion = "0.1.0"\nedition = "2024"\n'
                f'publish = false\n\n[dependencies]\nrover-qa-u3-attr = {{ path = "{attr}" }}\n')
    for m in range(args.modules):
        out = ["use rover_qa_u3_attr::ty;", ""]
        for i in range(40):
            out += ["#[ty(cast)]", f"pub struct S{i} {{", "    pub v: u32,", "}", "",
                    f"impl S{i} {{", f"    pub fn get(&self) -> u32 {{", f"        self.v + {i}", "    }", "}", ""]
        with open(os.path.join(src, "generated", f"m{m}.rs"), "w") as f:
            f.write("\n".join(out))
    with open(os.path.join(src, "generated.rs"), "w") as f:
        f.write("".join(f"pub mod m{m};\n" for m in range(args.modules)))
    body = "\n".join(f'        let s{i} = "text {i}";' for i in range(30))
    for name, attribute in (("attr_body", "#[ty(scope)]\n"), ("plain_body", "")):
        with open(os.path.join(src, f"{name}.rs"), "w") as f:
            f.write(f"use rover_qa_u3_attr::ty;\n\npub struct Color(u32);\n\n{attribute}impl Color {{\n"
                    f"    pub fn describe(&self) -> u32 {{\n{body}\n"
                    '        let edited = "cannot saturate spot color";\n'
                    "        self.0 + edited.len() as u32\n    }\n}\n")
    with open(os.path.join(src, "lib.rs"), "w") as f:
        f.write("#![allow(unused)]\n\nmod attr_body;\nmod generated;\nmod plain_body;\n")


if __name__ == "__main__":
    main()
