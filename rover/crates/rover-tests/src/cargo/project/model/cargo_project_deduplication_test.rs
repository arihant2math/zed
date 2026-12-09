//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/project/model/impl/CargoProjectDeduplicationTest.kt

use camino::Utf8PathBuf;
use rover_db::Change;
use rover_test_harness::file_tree::{FileTreeBuilder, file_tree};
use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::toolchain::ToolchainFixture;
use rover_test_harness::util::single_project;

use crate::runconfig::register_toolchain_tests;

const CLASS: &str = "CargoProjectDeduplicationTest";

pub fn register(runner: &mut CorpusRunner) {
    register_toolchain_tests(
        runner,
        CLASS,
        &[
            (
                "test subproject is removed when become a member of attached workspace",
                test_subproject_is_removed_when_become_a_member_of_attached_workspace,
            ),
            (
                "test 2 subprojects are removed when become members of attached workspace",
                test_2_subprojects_are_removed_when_become_members_of_attached_workspace,
            ),
            (
                "test one subproject is removed and one is excluded when become members of attached workspace",
                test_one_subproject_is_removed_and_one_is_excluded,
            ),
            (
                "test subproject is not removed is added as an external dependency to another project",
                test_subproject_is_not_removed_is_added_as_an_external_dependency,
            ),
        ],
    );
}

fn package(b: &mut FileTreeBuilder, dir: &str, name: &str) {
    b.dir(dir, |b| {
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

/// `VfsUtil.saveText(file, VfsUtil.loadText(file).replace("#", ""))`.
fn uncomment(f: &ToolchainFixture, relative: &str) {
    let text = f.load_text(relative).replace('#', "");
    f.save_text(relative, &text);
}

fn manifests(f: &ToolchainFixture) -> Vec<Utf8PathBuf> {
    let mut manifests: Vec<Utf8PathBuf> = f
        .cargo_projects()
        .all_projects()
        .iter()
        .map(|it| it.manifest().to_owned())
        .collect();
    manifests.sort();
    manifests
}

fn test_subproject_is_removed_when_become_a_member_of_attached_workspace(f: &mut ToolchainFixture) {
    let tree = file_tree(|b| {
        b.dir("root-project", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                #[workspace]
                #members = ["subproject"]

                [package]
                name = "root-project"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust("lib.rs", "");
            });
            package(b, "subproject", "subproject");
        });
    });
    f.create_in(&tree, f.cargo_project_directory());
    f.attach_cargo_projects(&[
        "root-project/Cargo.toml",
        "root-project/subproject/Cargo.toml",
    ]);
    assert_eq!(2, f.cargo_projects().all_projects().len());
    uncomment(f, "root-project/Cargo.toml");
    f.refresh_all_projects();
    assert_eq!(
        f.local_path("root-project/Cargo.toml"),
        single_project(f.cargo_projects()).manifest()
    );
}

fn test_2_subprojects_are_removed_when_become_members_of_attached_workspace(
    f: &mut ToolchainFixture,
) {
    let tree = file_tree(|b| {
        b.dir("root-project", |b| {
            b.toml(
                "__Cargo.toml",
                r#"
                [workspace]
                members = ["subproject_1", "subproject_2"]
            "#,
            );
            package(b, "subproject_1", "subproject_1");
            package(b, "subproject_2", "subproject_2");
        });
    });
    f.create_in(&tree, f.cargo_project_directory());
    f.attach_cargo_projects(&[
        "root-project/subproject_1/Cargo.toml",
        "root-project/subproject_2/Cargo.toml",
    ]);
    assert_eq!(2, f.cargo_projects().all_projects().len());

    let text = f.load_text("root-project/__Cargo.toml");
    let old = f
        .cargo_project_directory()
        .join("root-project/__Cargo.toml");
    f.save_text("root-project/Cargo.toml", &text);
    let mut change = Change::new();
    change.delete_file(old);
    f.db()
        .apply_change(change)
        .unwrap_or_else(|error| panic!("cannot apply the rename: {error}"));

    f.attach_cargo_project("root-project/Cargo.toml");
    assert_eq!(
        f.local_path("root-project/Cargo.toml"),
        single_project(f.cargo_projects()).manifest()
    );
}

fn test_one_subproject_is_removed_and_one_is_excluded(f: &mut ToolchainFixture) {
    let tree = file_tree(|b| {
        b.dir("root-project", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                #[workspace]
                #members = ["subproject_1"]
                #exclude = ["subproject_2"]

                [package]
                name = "root-project"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust("lib.rs", "");
            });
            package(b, "subproject_1", "subproject_1");
            package(b, "subproject_2", "subproject_2");
        });
    });
    f.create_in(&tree, f.cargo_project_directory());
    f.attach_cargo_projects(&[
        "root-project/subproject_1/Cargo.toml",
        "root-project/subproject_2/Cargo.toml",
    ]);
    assert_eq!(2, f.cargo_projects().all_projects().len());
    uncomment(f, "root-project/Cargo.toml");
    f.attach_cargo_project("root-project/Cargo.toml");
    let mut expected = vec![
        f.local_path("root-project/Cargo.toml"),
        f.local_path("root-project/subproject_2/Cargo.toml"),
    ];
    expected.sort();
    assert_eq!(expected, manifests(f));
}

fn test_subproject_is_not_removed_is_added_as_an_external_dependency(f: &mut ToolchainFixture) {
    let tree = file_tree(|b| {
        b.dir("root-project", |b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "root-project"
                version = "0.1.0"
                authors = []

                #[dependencies]
                #subproject = { path = "./subproject" }
            "#,
            );
            b.dir("src", |b| {
                b.rust("lib.rs", "");
            });
            package(b, "subproject", "subproject");
        });
    });
    f.create_in(&tree, f.cargo_project_directory());
    f.attach_cargo_projects(&[
        "root-project/Cargo.toml",
        "root-project/subproject/Cargo.toml",
    ]);
    assert_eq!(2, f.cargo_projects().all_projects().len());
    uncomment(f, "root-project/Cargo.toml");
    f.refresh_all_projects();
    let projects = f.cargo_projects().all_projects();
    assert!(projects.len() == 2);
    assert!(projects.iter().all(|it| it.workspace().is_some()));
}
