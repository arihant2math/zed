//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/CargoProjectServiceTest.kt

use super::PortedTest;
use rover_test_harness::file_tree::file_tree;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::toolchain::RsWithToolchainTestBase;

use super::toolchain_test;

const CLASS: &str = "CargoProjectServiceTest";

pub const TESTS: &[PortedTest] = &[toolchain_test(
    CLASS,
    "test finds project for file",
    finds_project_for_file,
)];

fn finds_project_for_file(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let tree = file_tree(|b| {
            b.dir("a", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "a"
                    version = "0.1.0"
                    authors = []
                "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "");
                });
            });
            b.dir("b", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "b"
                    version = "0.1.0"
                    authors = []

                    [workspace]
                    members = ["../c"]

                    [dependencies]
                    a = { path = "../a" }
                    d = { path = "../d" }
                "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "");
                });
            });
            b.dir("c", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "c"
                    version = "0.1.0"
                    authors = []
                    workspace = "../b"

                "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "");
                });
            });
            b.dir("d", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "d"
                    version = "0.1.0"
                    authors = []
                "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "");
                });
            });
        });
        let test_project = f.create_in(&tree, f.cargo_project_directory());
        f.attach_cargo_projects(&["a/Cargo.toml", "b/Cargo.toml", "d/Cargo.toml"]);
        let check_file = |relpath: &str, project_name: Option<&str>| {
            let file = test_project.path(relpath);
            f.fixture()
                .vfs()
                .find_file(&file)
                .unwrap_or_else(|| panic!("Can't find `{relpath}`"));
            let project = f.cargo_projects().find_project_for_file(&file);
            if project.as_ref().map(|it| it.presentable_name()) != project_name {
                panic!("Expected {project_name:?}, found {project:?} for {relpath}");
            }
        };
        check_file("a/src/lib.rs", Some("a"));
        check_file("b/src/lib.rs", Some("b"));
        check_file("c/src/lib.rs", Some("b"));
        check_file("d/src/lib.rs", Some("d"));
    });
}
