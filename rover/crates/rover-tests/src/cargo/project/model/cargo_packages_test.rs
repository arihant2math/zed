//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/model/CargoPackagesTest.kt

use rover_cargo::project::workspace::CargoWorkspace;
use rover_test_harness::file_tree::FileTreeBuilder;
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::ToolchainFixture;
use rover_test_harness::util::single_workspace;

use crate::runconfig::register_toolchain_tests;

const CLASS: &str = "CargoPackagesTest";

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        CLASS,
        &[
            (
                "test target specific dependencies",
                test_target_specific_dependencies,
            ),
            (
                "test target specific dependencies with build target",
                test_target_specific_dependencies_with_build_target,
            ),
            (
                "test target specific dependencies with multiple build targets",
                test_target_specific_dependencies_with_multiple_build_targets,
            ),
            (
                "test target specific dependencies with custom build target",
                test_target_specific_dependencies_with_custom_build_target,
            ),
        ],
    );
}

fn dependency_package(b: &mut FileTreeBuilder, name: &str) {
    b.dir(name, |b| {
        b.toml(
            "Cargo.toml",
            &format!(
                r#"
                [package]
                name = "{name}"
                version = "0.1.0"
                authors = []
            "#
            ),
        );
        b.dir("src", |b| {
            b.rust("lib.rs", "");
        });
    });
}

#[track_caller]
fn check_package(workspace: &CargoWorkspace, name: &str, should_exist: bool) {
    let pkg = workspace.packages().find(|it| it.name() == name);
    if should_exist {
        assert!(pkg.is_some(), "Can't find `{name}` in workspace");
    } else {
        assert!(
            pkg.is_none(),
            "Workspace shouldn't contain `{name}` package"
        );
    }
}

fn test_target_specific_dependencies(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "sandbox"
            version = "0.1.0"
            authors = []

            [dependencies]
            common_package = { path = "common_package" }

            [target.'cfg(unix)'.dependencies]
            unix_package = { path = "unix_package" }

            [target.'cfg(windows)'.dependencies]
            windows_package = { path = "windows_package" }
        "#,
        );
        b.dir("src", |b| {
            b.rust("lib.rs", "");
        });
        dependency_package(b, "common_package");
        dependency_package(b, "unix_package");
        dependency_package(b, "windows_package");
    });
    let workspace = single_workspace(f.cargo_projects());
    check_package(&workspace, "common_package", true);
    check_package(&workspace, "unix_package", cfg!(unix));
    check_package(&workspace, "windows_package", cfg!(windows));
}

fn test_target_specific_dependencies_with_build_target(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        b.dir(".cargo", |b| {
            b.toml(
                "config.toml",
                r#"
                [build]
                target = "x86_64-pc-windows-msvc"
            "#,
            );
        });
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "sandbox"
            version = "0.1.0"
            authors = []

            [dependencies]
            common_package = { path = "common_package" }

            [target.'cfg(unix)'.dependencies]
            unix_package = { path = "unix_package" }

            [target.'cfg(windows)'.dependencies]
            windows_package = { path = "windows_package" }
        "#,
        );
        b.dir("src", |b| {
            b.rust("lib.rs", "");
        });
        dependency_package(b, "common_package");
        dependency_package(b, "unix_package");
        dependency_package(b, "windows_package");
    });
    let workspace = single_workspace(f.cargo_projects());
    check_package(&workspace, "common_package", true);
    check_package(&workspace, "unix_package", false);
    check_package(&workspace, "windows_package", true);
}

fn test_target_specific_dependencies_with_multiple_build_targets(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        b.dir(".cargo", |b| {
            b.toml(
                "config.toml",
                r#"
                [build]
                target = ["x86_64-pc-windows-msvc", "i686-pc-windows-msvc"]
            "#,
            );
        });
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "sandbox"
            version = "0.1.0"
            authors = []

            [dependencies]
            common_package = { path = "common_package" }

            [target.'cfg(target_arch = "x86_64")'.dependencies]
            x86_64_package = { path = "x86_64_package" }

            [target.'cfg(target_arch = "x86")'.dependencies]
            i686_package = { path = "i686_package" }

            [target.'cfg(target_arch = "aarch64")'.dependencies]
            aarch64_package = { path = "aarch64_package" }
        "#,
        );
        b.dir("src", |b| {
            b.rust("lib.rs", "");
        });
        dependency_package(b, "common_package");
        dependency_package(b, "x86_64_package");
        dependency_package(b, "i686_package");
        dependency_package(b, "aarch64_package");
    });
    let workspace = single_workspace(f.cargo_projects());
    check_package(&workspace, "common_package", true);
    check_package(&workspace, "x86_64_package", true);
    check_package(&workspace, "i686_package", true);
    check_package(&workspace, "aarch64_package", false);
}

pub(crate) const CUSTOM_TARGET_JSON: &str = r#"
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
"#;

fn test_target_specific_dependencies_with_custom_build_target(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        b.dir(".cargo", |b| {
            b.toml(
                "config",
                r#"
                [build]
                target = "custom-target.json"
            "#,
            );
        });
        b.file("custom-target.json", Some(CUSTOM_TARGET_JSON));
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "sandbox"
            version = "0.1.0"
            authors = []

            [dependencies]
            common_package = { path = "common_package" }

            [target.'cfg(target_arch = "aarch64")'.dependencies]
            arm_package = { path = "arm_package" }

            [target.'cfg(target_arch = "x86_64")'.dependencies]
            x86_package = { path = "x86_package" }
        "#,
        );
        b.dir("src", |b| {
            b.rust("lib.rs", "");
        });
        dependency_package(b, "common_package");
        dependency_package(b, "arm_package");
        dependency_package(b, "x86_package");
    });
    let workspace = single_workspace(f.cargo_projects());
    check_package(&workspace, "common_package", true);
    check_package(&workspace, "arm_package", true);
    check_package(&workspace, "x86_package", false);
}
