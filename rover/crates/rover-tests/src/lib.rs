//! The intellij-rust test suite run against the Rover engine: [`engine::RoverEngine`]
//! implements the harness hooks with the real engine, and the five test binaries run the
//! extracted test corpus partitioned by area, together with the hand-ported tests.

pub mod engine;
mod runconfig;
mod slow_tests;

use std::sync::Arc;

use rover_test_harness::corpus;

/// The test binary running the tests of a Kotlin test file.
pub fn binary_of(kotlin: &str) -> &'static str {
    let path = kotlin.split_once("/org/").map_or(kotlin, |(_, rest)| rest);
    if path.starts_with("rust/lang/core/lexer/") || path.starts_with("rust/lang/core/parser/") {
        "syntax"
    } else if path.starts_with("rust/cargo/") {
        "cargo"
    } else if path.starts_with("rust/toml/") {
        "toml"
    } else if path.starts_with("rust/lang/") || path.starts_with("rust/stdext/") {
        "core"
    } else {
        "ide"
    }
}

fn select_syntax(kotlin: &str) -> bool {
    binary_of(kotlin) == "syntax"
}

fn select_cargo(kotlin: &str) -> bool {
    binary_of(kotlin) == "cargo"
}

fn select_core(kotlin: &str) -> bool {
    binary_of(kotlin) == "core"
}

fn select_ide(kotlin: &str) -> bool {
    binary_of(kotlin) == "ide"
}

fn select_toml(kotlin: &str) -> bool {
    binary_of(kotlin) == "toml"
}

/// The `main` of the test binary `binary`.
pub fn corpus_main(binary: &str) {
    let select = match binary {
        "syntax" => select_syntax,
        "cargo" => select_cargo,
        "core" => select_core,
        "ide" => select_ide,
        "toml" => select_toml,
        other => panic!("unknown test binary `{other}`"),
    };
    corpus::corpus_main_with(
        binary,
        select,
        Arc::new(engine::RoverEngine::new()),
        |runner| {
            runconfig::register(runner);
            slow_tests::register(runner);
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binaries_partition_by_area() {
        assert_eq!(
            binary_of("src/test/kotlin/org/rust/lang/core/parser/RsCompleteParsingTestCase.kt"),
            "syntax"
        );
        assert_eq!(
            binary_of("src/test/kotlin/org/rust/lang/core/resolve/RsResolveTest.kt"),
            "core"
        );
        assert_eq!(binary_of("src/test/kotlin/org/rust/cargo/X.kt"), "cargo");
        assert_eq!(binary_of("src/test/kotlin/org/rust/toml/X.kt"), "toml");
        assert_eq!(binary_of("src/test/kotlin/org/rust/ide/X.kt"), "ide");
        assert_eq!(
            binary_of("debugger/src/test/kotlin/org/rust/debugger/X.kt"),
            "ide"
        );
    }
}
