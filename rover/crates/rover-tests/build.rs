//! Collects the names of all testmarks of the engine crates, so that the testmarks named in
//! `@CheckTestmarkHit` annotations can be looked up by name.

use std::collections::BTreeSet;
use std::path::Path;

fn collect(dir: &Path, names: &mut BTreeSet<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect(&path, names);
        } else if path.extension().is_some_and(|it| it == "rs") {
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            for (index, _) in text.match_indices("Testmark::new(\"") {
                let rest = &text[index + "Testmark::new(\"".len()..];
                if let Some(end) = rest.find('"') {
                    names.insert(rest[..end].to_owned());
                }
            }
        }
    }
}

fn main() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut names = BTreeSet::new();
    for krate in [
        "rover-base",
        "rover-syntax",
        "rover-cargo",
        "rover-db",
        "rover-core",
        "rover-ide",
        "rover-toml",
    ] {
        let src = crates.join(krate).join("src");
        println!("cargo::rerun-if-changed={}", src.display());
        collect(&src, &mut names);
    }
    let list: Vec<String> = names.iter().map(|it| format!("{it:?}")).collect();
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("testmarks.rs");
    std::fs::write(
        out,
        format!(
            "pub const TESTMARK_NAMES: &[&str] = &[{}];\n",
            list.join(", ")
        ),
    )
    .unwrap();
}
