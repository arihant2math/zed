//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/model/CargoStdlibPackagesTest.kt

use rover_base::experiments::{Experiments, RsExperiments};
use rover_cargo::project::workspace::standard_library::{StandardLibrary, StdlibDataFetcher};
use rover_cargo::project::workspace::{FeatureState, PackageOrigin};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::ToolchainFixture;
use rover_test_harness::util::{
    check_feature_state, single_project, single_workspace, workspace_or_fail,
};

use super::CUSTOM_TARGET_JSON;
use crate::runconfig::register_toolchain_tests;

const CLASS: &str = "CargoStdlibPackagesTest";

const HASHBROWN: &str = "hashbrown";

/// Some stdlib dependencies for non default (from IDE point of view) build targets.
const TARGET_SPECIFIC_DEPENDENCIES: &[&str] =
    &["wasi", "hermit-abi", "dlmalloc", "fortanix-sgx-abi"];

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        CLASS,
        &[
            ("test stdlib dependency", test_stdlib_dependency),
            (
                "test target specific dependencies with custom build target",
                test_target_specific_dependencies_with_custom_build_target,
            ),
            (
                "test recover corrupted stdlib dependency directory",
                test_recover_corrupted_stdlib_dependency_directory,
            ),
        ],
    );
}

/// `fetchActualStdlibMetadata = true`.
fn with_actual_stdlib_metadata(f: &mut ToolchainFixture, body: impl FnOnce(&mut ToolchainFixture)) {
    let _guard = Experiments::override_on_thread(RsExperiments::FETCH_ACTUAL_STDLIB_METADATA, true);
    body(f);
}

fn build_sandbox(f: &mut ToolchainFixture) {
    f.build_project(|b| {
        b.toml(
            "Cargo.toml",
            r#"
            [package]
            name = "sandbox"
            version = "0.1.0"
            authors = []
        "#,
        );
        b.dir("src", |b| {
            b.rust("lib.rs", "");
        });
    });
}

fn test_stdlib_dependency(f: &mut ToolchainFixture) {
    with_actual_stdlib_metadata(f, |f| {
        build_sandbox(f);
        let workspace = workspace_or_fail(&single_project(f.cargo_projects()));
        let hashbrown = workspace
            .packages()
            .find(|it| it.name() == HASHBROWN)
            .unwrap_or_else(|| panic!("no `{HASHBROWN}` package"));
        assert_eq!(PackageOrigin::StdlibDependency, hashbrown.origin());
        check_feature_state(
            &hashbrown,
            &"rustc-dep-of-std".to_owned(),
            FeatureState::Enabled,
        );
        check_feature_state(&hashbrown, &"default".to_owned(), FeatureState::Disabled);
        for name in TARGET_SPECIFIC_DEPENDENCIES {
            assert!(
                workspace.packages().all(|it| it.name() != *name),
                "{name} shouldn't be in stdlib dependencies because it's target-specific"
            );
        }
    });
}

fn test_target_specific_dependencies_with_custom_build_target(f: &mut ToolchainFixture) {
    with_actual_stdlib_metadata(f, |f| {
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
            "#,
            );
            b.dir("src", |b| {
                b.rust("lib.rs", "");
            });
        });
        let workspace = single_workspace(f.cargo_projects());
        let hashbrown = workspace
            .packages()
            .find(|it| it.name() == HASHBROWN)
            .unwrap_or_else(|| panic!("no `{HASHBROWN}` package"));
        assert_eq!(PackageOrigin::StdlibDependency, hashbrown.origin());
    });
}

fn test_recover_corrupted_stdlib_dependency_directory(f: &mut ToolchainFixture) {
    with_actual_stdlib_metadata(f, |f| {
        build_sandbox(f);
        let cargo_project = single_project(f.cargo_projects());
        let version = cargo_project
            .rustc_info()
            .and_then(|it| it.version.clone())
            .expect("no rustc version");
        let src_dir = f
            .toolchain()
            .stdlib_src
            .as_deref()
            .and_then(StandardLibrary::find_src_dir)
            .expect("no stdlib sources");
        let path = StdlibDataFetcher::stdlib_vendor_dir(&src_dir, &version)
            .expect("no stdlib vendor directory");
        // Corrupt vendor directory
        let _ = std::fs::remove_dir_all(path.join(HASHBROWN));

        f.refresh_all_projects();

        let workspace = single_workspace(f.cargo_projects());
        assert!(
            workspace.packages().any(|it| it.name() == HASHBROWN),
            "Stdlib must contain `{HASHBROWN}` package"
        );
    });
}
