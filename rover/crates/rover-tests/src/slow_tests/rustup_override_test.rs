//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/cargo/RustupOverrideTest.kt

use super::PortedTest;
use rover_cargo::toolchain::RustChannel;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::toolchain::RsWithToolchainTestBase;
use rover_test_harness::util::single_project;

use super::toolchain_test;

const CLASS: &str = "RustupOverrideTest";

pub const TESTS: &[PortedTest] = &[toolchain_test(CLASS, "test", test)];

fn test(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        f.build_project(|b| {
            b.toml(
                "rust-toolchain",
                r#"
                [toolchain]
                channel = "nightly"
            "#,
            );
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
                    fn main() {}
                "#,
                );
            });
        });
        let channel = single_project(f.cargo_projects())
            .rustc_info()
            .and_then(|it| it.version.as_ref())
            .map(|it| it.channel);
        assert_eq!(Some(RustChannel::Nightly), channel);
    });
}
