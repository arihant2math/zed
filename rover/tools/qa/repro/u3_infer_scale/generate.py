#!/usr/bin/env python3
"""Generates a crate where re-inferring one long function after an edit is slow (servo's `script`).

Usage: generate.py OUT_DIR [--modules 100] [--statements 300]

`--modules` × 30 structs with four derives, an inherent method and ten trait impls each (about 40,000
impls), and one function `big` of `--statements` statements calling `S::default()`, an inherent method,
`clone()` and a trait method. Edit the string literal on the line before the function's last
statement and measure edit-to-diagnostics:

    python3 rover/tools/qa/edit_latency.py --binary rover-lsp OUT_DIR src/lib.rs LINE 22   # LINE: `grep -n "edit here"`

The cost is linear in the number of statements (rover at 988254cd5f: about 5 ms per statement; 300
statements 1.6 s, rust-analyzer 0.53 s). servo: completion after any edit in a 280-line function of
`script/dom/element/element.rs` takes 2.7 s (60 ms without the edit); edit-to-diagnostics 2.1 s vs 0.48 s.
"""

import argparse
import os


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("out")
    ap.add_argument("--modules", type=int, default=100)
    ap.add_argument("--statements", type=int, default=300)
    args = ap.parse_args()
    src = os.path.join(args.out, "src")
    os.makedirs(src, exist_ok=True)
    with open(os.path.join(args.out, "Cargo.toml"), "w") as f:
        f.write('[workspace]\n\n[package]\nname = "rover-qa-u3-infer-scale"\nversion = "0.1.0"\nedition = "2024"\n'
                'publish = false\n\n[lints.rust]\ndead_code = "allow"\nunused = "allow"\n')
    traits = [f"T{t}" for t in range(10)]
    lines = [f"pub trait {t} {{\n    fn {t.lower()}_m(&self) -> u32 {{\n        0\n    }}\n}}\n" for t in traits]
    lines.append("macro_rules! impls {\n    ($($s:ident)*) => { $( "
                 + " ".join(f"impl crate::{t} for $s {{}}" for t in traits) + " )* };\n}\n")
    for m in range(args.modules):
        names = [f"S{i}" for i in range(30)]
        body = "".join(f"#[derive(Debug, Clone, PartialEq, Default)]\npub struct {n} {{\n    pub v: u32,\n}}\n\n"
                       f"impl {n} {{\n    pub fn get(&self) -> u32 {{\n        self.v\n    }}\n}}\n\n" for n in names)
        body += "impls!(" + " ".join(names) + ");\n"
        with open(os.path.join(src, f"m{m}.rs"), "w") as f:
            f.write(body)
        lines.append(f"pub mod m{m};")
    stmts = []
    for i in range(args.statements):
        m, s = i % args.modules, i % 30
        stmts.append(f"    let a{i} = crate::m{m}::S{s}::default();\n"
                     f"    total += a{i}.get() + a{i}.clone().t{i % 10}_m() + a{i}.v;")
    lines.append("\npub fn big() -> u32 {\n    let mut total = 0;\n" + "\n".join(stmts)
                 + '\n    let edited = "edit here";\n    total + edited.len() as u32\n}')
    with open(os.path.join(src, "lib.rs"), "w") as f:
        f.write("\n".join(lines) + "\n")


if __name__ == "__main__":
    main()
