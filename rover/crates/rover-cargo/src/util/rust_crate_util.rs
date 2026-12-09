//! Ported from intellij-rust: src/main/kotlin/org/rust/cargo/util/RustCrateUtil.kt

use std::sync::LazyLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StdLibType {
    /// An indispensable part of the stdlib.
    Root,
    /// A crate that can be used as a dependency if a corresponding feature is turned on.
    FeatureGated,
    /// A dependency that is not visible outside of the stdlib.
    Dependency,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StdLibInfo {
    pub name: String,
    pub type_: StdLibType,
    pub dependencies: Vec<String>,
}

impl StdLibInfo {
    pub fn new(name: &str, type_: StdLibType, dependencies: &[&str]) -> StdLibInfo {
        StdLibInfo {
            name: name.to_owned(),
            type_,
            dependencies: dependencies.iter().map(|it| it.to_string()).collect(),
        }
    }
}

pub struct AutoInjectedCrates;

impl AutoInjectedCrates {
    pub const STD: &str = "std";
    pub const CORE: &str = "core";
    pub const TEST: &str = "test";

    pub fn stdlib_crates() -> &'static [StdLibInfo] {
        &STDLIB_CRATES
    }
}

static STDLIB_CRATES: LazyLock<Vec<StdLibInfo>> = LazyLock::new(|| {
    use StdLibType::{FeatureGated, Root};
    const STD: &str = AutoInjectedCrates::STD;
    const CORE: &str = AutoInjectedCrates::CORE;
    const TEST: &str = AutoInjectedCrates::TEST;
    vec![
        // Roots
        StdLibInfo::new(CORE, Root, &[]),
        StdLibInfo::new(
            STD,
            Root,
            &[
                "alloc",
                "panic_unwind",
                "panic_abort",
                CORE,
                "libc",
                "compiler_builtins",
                "profiler_builtins",
                "unwind",
            ],
        ),
        StdLibInfo::new("alloc", Root, &[CORE, "compiler_builtins"]),
        StdLibInfo::new("proc_macro", Root, &[STD]),
        StdLibInfo::new(TEST, Root, &[STD, CORE, "libc", "getopts", "term"]),
        // Feature gated
        StdLibInfo::new("libc", FeatureGated, &[]),
        StdLibInfo::new(
            "panic_unwind",
            FeatureGated,
            &[CORE, "libc", "alloc", "unwind", "compiler_builtins"],
        ),
        StdLibInfo::new("compiler_builtins", FeatureGated, &[CORE]),
        StdLibInfo::new(
            "profiler_builtins",
            FeatureGated,
            &[CORE, "compiler_builtins"],
        ),
        StdLibInfo::new(
            "panic_abort",
            FeatureGated,
            &[CORE, "libc", "compiler_builtins"],
        ),
        StdLibInfo::new("unwind", FeatureGated, &[CORE, "libc", "compiler_builtins"]),
        StdLibInfo::new("term", FeatureGated, &[STD, CORE]),
        StdLibInfo::new("getopts", FeatureGated, &[STD, CORE]),
    ]
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stdlib_crates() {
        let crates = AutoInjectedCrates::stdlib_crates();
        assert_eq!(crates.len(), 13);
        let roots: Vec<_> = crates
            .iter()
            .filter(|it| it.type_ == StdLibType::Root)
            .map(|it| it.name.as_str())
            .collect();
        assert_eq!(roots, ["core", "std", "alloc", "proc_macro", "test"]);
        // Every dependency is a stdlib crate itself
        for info in crates {
            for dependency in &info.dependencies {
                assert!(
                    crates.iter().any(|it| &it.name == dependency),
                    "{dependency}"
                );
            }
        }
    }
}
