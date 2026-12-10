//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/CargoTomlRenameTest.kt

use rover_core::psi::element::AnyRsElement;
use rover_core::psi::rs_file::RsFile;
use rover_ide::refactoring::RenameTarget;
use rover_test_harness::file_tree::{FileTree, file_tree};
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

use crate::engine::rename;

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "CargoTomlRenameTest",
        "test rename path 1",
        test_rename_path_1,
    );
    runner.register_ported(
        "CargoTomlRenameTest",
        "test rename path 2",
        test_rename_path_2,
    );
}

/// `doTest(before, after, elementPath, newName)`: renames the file or directory at
/// `element_path`.
fn do_test(
    ctx: &MethodContext<'_>,
    before: &FileTree,
    after: &FileTree,
    element_path: &str,
    new_name: &str,
) {
    ctx.run(|fixture| {
        let project = fixture.create_file_tree(before);
        let path = project.path(element_path);
        let file = fixture
            .vfs()
            .find_file(&path)
            .unwrap_or_else(|| panic!("Can't find `{element_path}`"));
        let target = if file.is_directory() {
            RenameTarget::Directory(path.clone())
        } else {
            let file = RsFile::from_file_id(fixture.db(), file.file_id())
                .unwrap_or_else(|| panic!("`{element_path}` is not a Rust file"));
            RenameTarget::Element(AnyRsElement::from(file))
        };
        expect_hook(rename(fixture.db(), None, target, new_name, false));
        after.assert_equals(fixture.db(), fixture.project_dir());
    });
}

fn test_rename_path_1(ctx: &MethodContext<'_>) {
    let before = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [lib]
                path = "foo.rs"
            "#,
        );
        b.rust("foo.rs", "");
    });
    let after = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [lib]
                path = "bar.rs"
            "#,
        );
        b.rust("bar.rs", "");
    });
    do_test(ctx, &before, &after, "foo.rs", "bar");
}

fn test_rename_path_2(ctx: &MethodContext<'_>) {
    let before = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [dependencies]
                bar = { path = '''foo/bar''' }
            "#,
        );
        b.dir("foo", |b| {
            b.dir("bar", |_| {});
        });
    });
    let after = file_tree(|b| {
        b.toml(
            "Cargo.toml",
            r#"
                [dependencies]
                bar = { path = '''foo/baz''' }
            "#,
        );
        b.dir("foo", |b| {
            b.dir("baz", |_| {});
        });
    });
    do_test(ctx, &before, &after, "foo/bar", "baz");
}
