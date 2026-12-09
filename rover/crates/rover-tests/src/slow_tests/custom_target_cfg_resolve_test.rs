//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/lang/resolve/CustomTargetCfgResolveTest.kt

use super::PortedTest;
use rover_test_harness::file_tree::ResolveExpectation;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::toolchain::RsWithToolchainTestBase;

use super::toolchain_test;

const CLASS: &str = "CustomTargetCfgResolveTest";

pub const TESTS: &[PortedTest] = &[
    toolchain_test(
        CLASS,
        "test custom build-in compiler target",
        custom_build_in_compiler_target,
    ),
    toolchain_test(CLASS, "test custom json target", custom_json_target),
];

fn custom_build_in_compiler_target(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "foo"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir(".cargo", |b| {
                b.toml(
                    "config",
                    r#"
                    [build]
                    target = "wasm32-unknown-unknown"
                "#,
                );
            });
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    #[cfg(not(target_arch = "wasm32"))]
                    mod disabled;
                    #[cfg(target_arch = "wasm32")]
                    mod enabled;

                    #[cfg(not(target_arch = "wasm32"))]
                    pub use disabled::function_under_cfg;
                    #[cfg(target_arch = "wasm32")]
                    pub use enabled::function_under_cfg;

                    fn main() {
                        function_under_cfg();
                            //^
                    }
                "#,
                );
                b.rust(
                    "disabled.rs",
                    r#"
                    pub fn function_under_cfg() {}
                "#,
                );
                b.rust(
                    "enabled.rs",
                    r#"
                    pub fn function_under_cfg() {}
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../src/enabled.rs"),
        );
    });
}

fn custom_json_target(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "foo"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir(".cargo", |b| {
                b.toml(
                    "config",
                    r#"
                    [build]
                    target = "custom-target.json"
                "#,
                );
            });
            b.file(
                "custom-target.json",
                Some(
                    r#"
                {
                    "llvm-target": "aarch64-unknown-none",
                    "data-layout": "e-m:e-i64:64-f80:128-n8:16:32:64-S128",
                    "arch": "aarch64",
                    "target-endian": "little",
                    "target-pointer-width": "64",
                    "target-c-int-width": "32",
                    "os": "none",
                    "executables": true,
                    "linker-flavor": "ld.lld",
                    "linker": "rust-lld",
                    "panic-strategy": "abort",
                    "disable-redzone": true,
                    "features": "-mmx,-sse,+soft-float"
                }
            "#,
                ),
            );
            b.dir("src", |b| {
                b.rust(
                    "main.rs",
                    r#"
                    #[cfg(not(target_arch = "aarch64"))]
                    mod disabled;
                    #[cfg(target_arch = "aarch64")]
                    mod enabled;

                    #[cfg(not(target_arch = "aarch64"))]
                    pub use disabled::function_under_cfg;
                    #[cfg(target_arch = "aarch64")]
                    pub use enabled::function_under_cfg;

                    fn main() {
                        function_under_cfg();
                            //^
                    }
                "#,
                );
                b.rust(
                    "disabled.rs",
                    r#"
                    pub fn function_under_cfg() {}
                "#,
                );
                b.rust(
                    "enabled.rs",
                    r#"
                    pub fn function_under_cfg() {}
                "#,
                );
            });
        });
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/main.rs",
            ResolveExpectation::to_file(".../src/enabled.rs"),
        );
    });
}
