//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/filters/RsBacktraceFilterCargoTest.kt

use rover_ide::runconfig::filters::RsBacktraceFilter;
use rover_test_harness::file_tree::file_tree;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::ToolchainFixture;
use rover_test_harness::util::single_workspace;

use super::highlight_filter_test_base::check_highlights;
use crate::runconfig::register_toolchain_tests;

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        "RsBacktraceFilterCargoTest",
        &[
            (
                "test resolve cargo crate git registry",
                test_resolve_cargo_crate_git_registry,
            ),
            (
                "test resolve cargo crate sparse registry",
                test_resolve_cargo_crate_sparse_registry,
            ),
        ],
    );
}

fn filter(f: &ToolchainFixture) -> RsBacktraceFilter {
    RsBacktraceFilter::new(
        Some(f.cargo_project_directory().clone()),
        Some(single_workspace(f.cargo_projects())),
    )
}

fn create_left_pad_project(f: &ToolchainFixture) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []

            [dependencies]
            left-pad = "=1.0.1"
        "#,
        );
        b.dir("src", |b| {
            b.rust("lib.rs", "");
        });
    });
    f.create(&tree);
}

fn test_resolve_cargo_crate_git_registry(f: &mut ToolchainFixture) {
    create_left_pad_project(f);
    check_highlights(
        f.db(),
        &filter(f),
        " at /cargo/registry/src/github.com-1ecc6299db9ec823/left-pad-1.0.1/src/lib.rs:21",
        " at [/cargo/registry/src/github.com-1ecc6299db9ec823/left-pad-1.0.1/src/lib.rs:21 -> lib.rs]",
        0,
    );
}

fn test_resolve_cargo_crate_sparse_registry(f: &mut ToolchainFixture) {
    create_left_pad_project(f);
    check_highlights(
        f.db(),
        &filter(f),
        " at /cargo/registry/src/index.crates.io-6f17d22bba15001f/left-pad-1.0.1/src/lib.rs:21",
        " at [/cargo/registry/src/index.crates.io-6f17d22bba15001f/left-pad-1.0.1/src/lib.rs:21 -> lib.rs]",
        0,
    );
}
