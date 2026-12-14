//! Regression tests for projects whose `cargo metadata` fails: a path dependency whose package
//! was renamed, and a `rust-toolchain.toml` pinning a toolchain that isn't installed. The
//! failure must be reported and the workspace members still analyzed with the standard library.

use std::sync::Arc;

use rover_base::openapiext::set_unit_test_mode;
use rover_cargo::project::model::UpdateStatus;
use rover_cargo::project::workspace::PackageOrigin;
use rover_test_harness::file_tree::ResolveExpectation;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::toolchain::RsWithToolchainTestBase;
use rover_test_harness::util::single_project;

use crate::engine::RoverEngine;

fn toolchain_test() -> RsWithToolchainTestBase {
    set_unit_test_mode(true);
    RsWithToolchainTestBase::new(RsTestBase::new().hooks(Arc::new(RoverEngine::new())))
}

#[test]
fn renamed_path_dependency_loads_the_workspace_members_without_dependencies() {
    toolchain_test().run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [workspace]
                members = ["member"]

                [package]
                name = "app"
                version = "0.1.0"
                edition = "2021"

                [dependencies]
                member = { path = "member" }
                "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    pub fn app() -> Option<u32> {
                        Some(1)
                    } //^
                    "#,
                );
            });
            b.dir("member", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "member-renamed"
                    version = "0.1.0"
                    edition = "2021"
                    "#,
                );
                b.dir("src", |b| {
                    b.rust(
                        "lib.rs",
                        r#"
                        pub fn member() -> u32 { helper() }
                                               //^
                        fn helper() -> u32 { 1 }
                        "#,
                    );
                });
            });
        });

        let cargo_project = single_project(f.cargo_projects());
        let UpdateStatus::UpdateFailed(reason) = cargo_project.workspace_status() else {
            panic!("the failed `cargo metadata` must be reported");
        };
        assert!(
            reason.contains("no matching package named `member` found"),
            "{reason}"
        );
        let mut members: Vec<String> = cargo_project
            .workspace()
            .expect("the workspace members are loaded")
            .packages()
            .filter(|it| it.origin() == PackageOrigin::Workspace)
            .map(|it| it.name().to_owned())
            .collect();
        members.sort();
        assert_eq!(members, ["app", "member-renamed"]);

        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/lib.rs",
            ResolveExpectation::RESOLVED,
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "member/src/lib.rs",
            ResolveExpectation::to_crate("member-renamed 0.1.0"),
        );
    });
}

#[test]
fn path_dependency_of_an_unsatisfiable_version_resolves_to_the_workspace_member() {
    toolchain_test().run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [workspace]
                members = ["util"]

                [package]
                name = "app"
                version = "0.1.0"
                edition = "2021"

                [dependencies]
                util = { path = "util", version = "2" }
                "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    pub fn app() -> u32 {
                        util::util()
                    }       //^
                    "#,
                );
            });
            b.dir("util", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "util"
                    version = "0.1.0"
                    edition = "2021"
                    "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "pub fn util() -> u32 { 1 }\n");
                });
            });
        });

        let cargo_project = single_project(f.cargo_projects());
        let UpdateStatus::UpdateFailed(reason) = cargo_project.workspace_status() else {
            panic!("the failed `cargo metadata` must be reported");
        };
        assert!(
            reason.contains("failed to select a version for the requirement `util = \"^2\"`"),
            "{reason}"
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/lib.rs",
            ResolveExpectation::to_crate("util 0.1.0"),
        );
    });
}

#[test]
fn failing_refresh_keeps_the_workspace_of_the_last_successful_sync() {
    toolchain_test().run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [workspace]
                members = ["util"]

                [package]
                name = "app"
                version = "0.1.0"
                edition = "2021"

                [dependencies]
                util = { path = "util" }
                "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    pub fn app() -> u32 {
                        util::util()
                    }       //^
                    "#,
                );
            });
            b.dir("util", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "util"
                    version = "0.1.0"
                    edition = "2021"
                    "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "pub fn util() -> u32 { 1 }\n");
                });
            });
        });
        assert_eq!(
            single_project(f.cargo_projects()).merged_status(),
            UpdateStatus::UpToDate
        );

        let manifest = f
            .load_text("util/Cargo.toml")
            .replace("\"util\"", "\"util-renamed\"");
        f.save_text("util/Cargo.toml", &manifest);
        f.refresh_all_projects();

        let cargo_project = single_project(f.cargo_projects());
        let UpdateStatus::UpdateFailed(reason) = cargo_project.workspace_status() else {
            panic!("the failed `cargo metadata` must be reported");
        };
        assert!(!reason.contains("without their dependencies"), "{reason}");
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/lib.rs",
            ResolveExpectation::to_crate("util 0.1.0"),
        );
    });
}

#[test]
fn missing_pinned_toolchain_falls_back_to_the_default_toolchain() {
    let pinned = "rover-u3-missing-toolchain";
    let source = std::env::var("RUSTUP_TOOLCHAIN_SOURCE").ok();
    let explicit = std::env::var("RUSTUP_TOOLCHAIN").is_ok_and(|it| !it.is_empty())
        && source.is_none_or(|it| it == "env");
    if explicit {
        eprintln!("SKIP: RUSTUP_TOOLCHAIN set by the user wins over toolchain files");
        return;
    }
    toolchain_test().run(|f| {
        let project = f.build_project(|b| {
            b.toml(
                "rust-toolchain.toml",
                &format!("[toolchain]\nchannel = \"{pinned}\"\n"),
            );
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "pinned"
                version = "0.1.0"
                edition = "2021"
                "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    pub fn pinned() -> Option<u32> {
                        Some(1)
                    } //^
                    "#,
                );
            });
        });

        let cargo_project = single_project(f.cargo_projects());
        assert_eq!(cargo_project.merged_status(), UpdateStatus::UpToDate);
        let warnings = cargo_project.sync_warnings();
        assert!(
            warnings.len() == 1
                && warnings[0].contains(&format!("Toolchain `{pinned}`"))
                && warnings[0].contains("is not installed, using the default toolchain"),
            "{warnings:?}"
        );
        project.check_reference_is_resolved(
            f.fixture(),
            "RsPath",
            "src/lib.rs",
            ResolveExpectation::RESOLVED,
        );
    });
}
