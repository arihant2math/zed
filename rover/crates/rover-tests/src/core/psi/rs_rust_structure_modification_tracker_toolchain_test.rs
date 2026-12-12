//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/RsRustStructureModificationTrackerToolchainTest.kt

use rover_test_harness::file_tree::file_tree;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::ToolchainFixture;

use crate::runconfig::register_toolchain_tests;

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        "RsRustStructureModificationTrackerToolchainTest",
        &[(
            "test mod count incremented on project refresh",
            test_mod_count_incremented_on_project_refresh,
        )],
    );
}

fn test_mod_count_incremented_on_project_refresh(f: &mut ToolchainFixture) {
    let tree = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [package]
                name = "hello"
                version = "0.1.0"
                authors = []
            "#,
        );
        b.dir("src", |b| {
            b.rust(
                "main.rs",
                r#"
                    fn main() { }
                "#,
            );
        });
    });
    f.create(&tree);
    let mod_count =
        |f: &ToolchainFixture| f.fixture().db().revisions().rust_structure_tracker().get();
    let old_count = mod_count(f);
    f.refresh_all_projects();
    assert!(mod_count(f) > old_count);
}
