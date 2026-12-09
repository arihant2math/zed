//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/RsUnusedImportWithToolchainInspectionTest.kt

use super::PortedTest;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::harness::HighlightFlags;
use rover_test_harness::toolchain::RsWithToolchainAnnotationTestBase;
use rover_test_harness::util::expect_failure;

use super::toolchain_test;

const CLASS: &str = "RsUnusedImportWithToolchainInspectionTest";

pub const TESTS: &[PortedTest] = &[
    toolchain_test(
        CLASS,
        "test unused imports, usages in serde attribute (current mod)",
        unused_imports_usages_in_serde_attribute_current_mod,
    ),
    toolchain_test(
        CLASS,
        "test unused imports, usages in serde attribute (other mod)",
        unused_imports_usages_in_serde_attribute_other_mod,
    ),
];

fn test_base(base: &RsTestBase) -> RsWithToolchainAnnotationTestBase {
    RsWithToolchainAnnotationTestBase::with_inspection(base, "RsUnusedImportInspection")
}

fn unused_imports_usages_in_serde_attribute_current_mod(base: &RsTestBase) {
    test_base(base).check(HighlightFlags::default(), |b| {
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "hello"
            version = "0.1.0"
            authors = []
            edition = "2018"

            [dependencies]
            serde = { version = "1.0", features = ["derive"] }
            serde_json = "1.0"
        "#,
        );
        b.dir("src", |b| {
            b.rust(
                "lib.rs",
                r#"
                mod inner {/*caret*/
                    pub fn func() -> i32 { 1 }
                }
                use inner::func;

                #[derive(serde::Deserialize)]
                struct Foo {
                    #[serde(default = "func")]
                    field: i32,
                }
            "#,
            );
        });
    });
}

fn unused_imports_usages_in_serde_attribute_other_mod(base: &RsTestBase) {
    let message = expect_failure(|| {
        test_base(base).check(HighlightFlags::default(), |b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "hello"
                version = "0.1.0"
                authors = []
                edition = "2018"

                [dependencies]
                serde = { version = "1.0", features = ["derive"] }
                serde_json = "1.0"
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    mod mod1 {/*caret*/
                        pub fn func() -> i32 { 1 }
                    }
                    use mod1::func;

                    mod mod2 {
                        #[derive(serde::Deserialize)]
                        struct Foo {
                            #[serde(default = "super::func")]
                            field: i32,
                        }
                    }
                "#,
                );
            });
        });
    });
    // `expect<ComparisonFailure>`: only a highlighting mismatch is the expected failure.
    assert!(
        message.starts_with("highlighting differs"),
        "Expected a highlighting mismatch, got: {message}"
    );
}
