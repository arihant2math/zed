//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/RenameTest.kt

use rover_base::openapiext::TestmarkPred;
use rover_core::psi::element::{AnyRsElement, PsiNode, RsNode};
use rover_core::psi::ext::*;
use rover_core::psi::rs_file::RsFile;
use rover_db::Change;
use rover_ide::refactoring::RenameTarget;
use rover_ide::refactoring::rs_directory_rename_processor::RsDirectoryRenameProcessorTestmarks;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsModDeclItem;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::check_by_text;
use rover_test_harness::hooks::{RefactoringRequest, expect_hook};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};
use rover_test_harness::markers::replace_caret_marker;
use rover_test_harness::util::trim_indent;
use smol_str::SmolStr;

use crate::engine::rename;

const CLASS: &str = "RenameTest";

type TestFn = fn(&MethodContext<'_>);

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", do_test_driver);
    runner.register(CLASS, "doTestByFileTree", do_test_by_file_tree_driver);
    let tests: &[(&str, TestFn)] = &[
        ("test rename file", test_rename_file),
        ("test rename mod declaration", test_rename_mod_declaration),
        ("test rename file to mod_rs", test_rename_file_to_mod_rs),
        (
            "test rename mod declaration for dir module",
            test_rename_mod_declaration_for_dir_module,
        ),
        (
            "test rename dir for dir module",
            test_rename_dir_for_dir_module,
        ),
        (
            "test do not invoke rename refactoring for directory outside of cargo project",
            test_do_not_invoke_rename_refactoring_for_directory_outside_of_cargo_project,
        ),
        ("test rename file to keyword", test_rename_file_to_keyword),
        (
            "test handle file references in include macro",
            test_handle_file_references_in_include_macro,
        ),
        (
            "test handle file references in path attribute",
            test_handle_file_references_in_path_attribute,
        ),
        ("test change file type", test_change_file_type),
    ];
    for &(name, test) in tests {
        runner.register_ported(CLASS, name, test);
    }
}

/// `myFixture.renameElement(myFixture.elementAtCaret, newName, searchInComments, _)`.
fn rename_element_at_caret(fixture: &mut TestFixture, new_name: &str, search_in_comments: bool) {
    let hooks = fixture.hooks().clone();
    let request = RefactoringRequest {
        kind: SmolStr::new("rename"),
        options: serde_json::json!({
            "new_name": new_name,
            "search_in_comments": search_in_comments,
        }),
    };
    fixture.with_editor(|db, editor| expect_hook(hooks.refactor(db, editor, &request)));
}

/// `doTest(newName, before, after)`: renames with `searchInComments` and
/// `searchTextOccurrences`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let new_name = call.string(0)?;
    let before = trim_indent(call.string(1)?);
    let after = trim_indent(call.string(2)?);
    ctx.base().run(|fixture| {
        check_by_text(fixture, &before, &after, "main.rs", |fixture| {
            rename_element_at_caret(fixture, new_name, true);
        });
    });
    Ok(())
}

/// `doTestByFileTree(newName, before, after)`.
fn do_test_by_file_tree_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let new_name = call.string(0)?;
    let before = call.string(1)?;
    let after = call.string(2)?;
    ctx.base().run(|fixture| {
        check_by_directory(fixture, before, after, |fixture, file_with_caret| {
            fixture.configure_from_temp_project_file(file_with_caret);
            rename_element_at_caret(fixture, new_name, false);
        });
    });
    Ok(())
}

/// `checkByDirectory(before, after) { action }`.
#[track_caller]
fn check_by_directory(
    fixture: &mut TestFixture,
    before: &str,
    after: &str,
    action: impl FnOnce(&mut TestFixture, &str),
) {
    let project = fixture.create_file_tree(&file_tree_from_text(before));
    let file_with_caret = if project.has_file_with_caret() {
        project.file_with_caret().to_owned()
    } else {
        String::new()
    };
    action(fixture, &file_with_caret);
    file_tree_from_text(&replace_caret_marker(after))
        .assert_equals(fixture.db(), fixture.project_dir());
}

/// `myFixture.configureFromTempProjectFile(path)` as a Rust file element.
fn rust_file(fixture: &mut TestFixture, relative: &str) -> AnyRsElement {
    let file_id = fixture.configure_from_temp_project_file(relative);
    AnyRsElement::from(RsFile::from_file_id(fixture.db(), file_id).expect("a Rust file"))
}

/// `myFixture.renameElement(element, newName)`.
#[track_caller]
fn rename_element(fixture: &mut TestFixture, target: RenameTarget, new_name: &str) {
    expect_hook(rename(fixture.db(), None, target, new_name, false));
}

/// The single `mod foo` declaration of `main.rs`, opened in the editor.
fn single_mod_decl(fixture: &mut TestFixture) -> PsiNode<RsNode> {
    fixture.configure_from_temp_project_file("main.rs");
    let root = fixture
        .db()
        .rust_syntax(fixture.file_id())
        .expect("a Rust file");
    let mut mods = root.descendants().filter_map(RsModDeclItem::cast);
    let (Some(mod_decl), None) = (mods.next(), mods.next()) else {
        panic!("Expected a single `mod` declaration");
    };
    let mod_decl = PsiNode::new(mod_decl);
    assert!(mod_decl.name(fixture.db()).as_deref() == Some("foo"));
    mod_decl.upcast()
}

/// The file `mod.reference.resolve()` of the single `mod` declaration of `main.rs`.
fn resolve_single_mod_decl(fixture: &mut TestFixture) -> AnyRsElement {
    let mod_decl = single_mod_decl(fixture);
    let db = fixture.db();
    mod_decl
        .reference(db)
        .and_then(|it| it.resolve(db))
        .expect("the `mod` declaration resolves")
}

fn test_rename_file(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_by_directory(
            fixture,
            "
    //- main.rs
        use foo::Spam;
        mod foo;

        fn main() { let _ = Spam::Quux; }
    //- foo.rs
        pub enum Spam { Quux, Eggs }
    ",
            "
    //- main.rs
        use bar::Spam;
        mod bar;

        fn main() { let _ = Spam::Quux; }
    //- bar.rs
        pub enum Spam { Quux, Eggs }
    ",
            |fixture, _| {
                let file = rust_file(fixture, "foo.rs");
                rename_element(fixture, RenameTarget::Element(file), "bar.rs");
            },
        );
    });
}

fn test_rename_mod_declaration(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_by_directory(
            fixture,
            "
    //- main.rs
        use foo::Spam;
        mod foo;

        fn main() { let _ = Spam::Quux; }
    //- foo.rs
        pub enum Spam { Quux, Eggs }
    ",
            "
    //- main.rs
        use bar::Spam;
        mod bar;

        fn main() { let _ = Spam::Quux; }
    //- bar.rs
        pub enum Spam { Quux, Eggs }
    ",
            |fixture, _| {
                let file = resolve_single_mod_decl(fixture);
                rename_element(fixture, RenameTarget::Element(file), "bar");
            },
        );
    });
}

fn test_rename_file_to_mod_rs(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_by_directory(
            fixture,
            "
    //- main.rs
        use foo::Spam;
        mod foo;

        fn main() { let _ = Spam::Quux; }
    //- foo.rs
        pub enum Spam { Quux, Eggs }
    ",
            "
    //- main.rs
        use r#mod::Spam;
        mod r#mod;

        fn main() { let _ = Spam::Quux; }
    //- mod.rs
        pub enum Spam { Quux, Eggs }
    ",
            |fixture, _| {
                let file = rust_file(fixture, "foo.rs");
                rename_element(fixture, RenameTarget::Element(file), "mod.rs");
            },
        );
    });
}

fn test_rename_mod_declaration_for_dir_module(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_by_directory(
            fixture,
            "
    //- main.rs
        use foo::Spam;
        mod foo;

        fn main() { let _ = Spam::Quux; }
    //- foo/mod.rs
        pub enum Spam { Quux, Eggs }
    ",
            "
    //- main.rs
        use bar::Spam;
        mod bar;

        fn main() { let _ = Spam::Quux; }
    //- bar/mod.rs
        pub enum Spam { Quux, Eggs }
    ",
            |fixture, _| {
                let file = resolve_single_mod_decl(fixture);
                rename_element(fixture, RenameTarget::Element(file), "bar");
            },
        );
    });
}

fn test_rename_dir_for_dir_module(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_by_directory(
            fixture,
            "
    //- main.rs
        use foo::Spam;
        mod foo;

        fn main() { let _ = Spam::Quux; }
    //- foo/mod.rs
        pub enum Spam { Quux, Eggs }
    ",
            "
    //- main.rs
        use bar::Spam;
        mod bar;

        fn main() { let _ = Spam::Quux; }
    //- bar/mod.rs
        pub enum Spam { Quux, Eggs }
    ",
            |fixture, _| {
                single_mod_decl(fixture);
                let file = rust_file(fixture, "foo/mod.rs");
                rename_element(fixture, RenameTarget::Element(file), "bar");
            },
        );
    });
}

fn test_do_not_invoke_rename_refactoring_for_directory_outside_of_cargo_project(
    ctx: &MethodContext<'_>,
) {
    ctx.run(|fixture| {
        let dir = fixture.path("dir");
        fixture
            .vfs()
            .create_directory(&dir)
            .unwrap_or_else(|error| panic!("cannot create `dir`: {error}"));
        let mut change = Change::new();
        change.reload_file(dir.clone());
        fixture
            .db()
            .apply_change(change)
            .unwrap_or_else(|error| panic!("cannot create `dir`: {error}"));
        RsDirectoryRenameProcessorTestmarks::RUST_DIR_RENAME_HANDLER.check_not_hit(|| {
            expect_hook(rename(
                fixture.db(),
                None,
                RenameTarget::Directory(dir),
                "dir2",
                false,
            ));
        });
    });
}

fn test_rename_file_to_keyword(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_by_directory(
            fixture,
            r#"
    //- main.rs
        mod foo;
        use foo::bar;

        fn main() {
            bar();
        }
    //- foo.rs
        pub fn bar() { println!("Bar"); }
    "#,
            r#"
    //- main.rs
        mod r#match;
        use r#match::bar;

        fn main() {
            bar();
        }
    //- match.rs
        pub fn bar() { println!("Bar"); }
    "#,
            |fixture, _| {
                let file = rust_file(fixture, "foo.rs");
                rename_element(fixture, RenameTarget::Element(file), "match");
            },
        );
    });
}

fn test_handle_file_references_in_include_macro(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_by_directory(
            fixture,
            r#"
        //- main.rs
            include!("foo.rs");
        //- foo.rs
            fn foo() {}
    "#,
            r#"
        //- main.rs
            include!("bar.rs");
        //- bar.rs
            fn foo() {}
    "#,
            |fixture, _| {
                let file = rust_file(fixture, "foo.rs");
                rename_element(fixture, RenameTarget::Element(file), "bar.rs");
            },
        );
    });
}

fn test_handle_file_references_in_path_attribute(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_by_directory(
            fixture,
            r#"
        //- main.rs
            #[path = "foo.rs"]
            mod baz;
        //- foo.rs
            fn foo() {}
    "#,
            r#"
        //- main.rs
            #[path = "bar.rs"]
            mod baz;
        //- bar.rs
            fn foo() {}
    "#,
            |fixture, _| {
                let file = rust_file(fixture, "foo.rs");
                rename_element(fixture, RenameTarget::Element(file), "bar.rs");
            },
        );
    });
}

/// A plain text file is renamed by the platform: `foo.txt` becomes the Rust file `foo.rs`.
fn test_change_file_type(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        check_by_directory(
            fixture,
            "
    //- foo.txt
        fn foo() {}
    ",
            "
    //- foo.rs
        fn foo() {}
    ",
            |fixture, _| {
                let file_id = fixture.configure_from_temp_project_file("foo.txt");
                let text = fixture.db().file_text(file_id).expect("a file");
                let mut change = Change::new();
                change.set_file_text(fixture.path("foo.rs"), text.to_string());
                change.delete_file(fixture.path("foo.txt"));
                fixture
                    .db()
                    .apply_change(change)
                    .unwrap_or_else(|error| panic!("cannot rename `foo.txt`: {error}"));
            },
        );
    });
}
