//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/macros/RsMacroExpansionCachingTest.kt

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use indexmap::IndexMap;
use rover_base::ids::FileId;
use rover_core::macros::macro_expansion_file_system::MacroExpansionFileSystem;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::psi::ext::psi_element::PsiElementExt;
use rover_core::psi::ext::rs_macro_call::RsMacroCallExt;
use rover_core::psi::ext::rs_possible_macro_call::RsPossibleMacroCallExt;
use rover_core::psi::rs_file::RsFile;
use rover_db::events::DumbModeChanged;
use rover_db::{Change, RoverDb};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFunction, RsMacroCall};
use rover_test_harness::file_tree::{TestProject, file_tree_from_text};
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::check_all_macro_expansions_in_file;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;
use rover_test_harness::util::trim_indent;

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsMacroExpansionCachingTest",
        [
            test_edit_call,
            test_edit_def_1,
            test_edit_def_2,
            test_edit_def_3,
            test_edit_def_4,
            test_stub_call_1,
            test_stub_call_2,
            test_add_a_call,
            test_add_a_second_call_1,
            test_add_a_second_call_2,
            test_remove_a_macro,
            test_edit_save_reload_document,
            test_add_1st_macro_to_expansion,
            test_add_2nd_macro_to_expansion,
            test_a_macro_change_that_leaves_the_first_2_letters_of_mixhash_the_same_as_before_the_change,
            test_macro_call_inside_an_impl_is_expanded_using_a_stub,
        ]
    );
}

/// `myFixture.type(text)` followed by `commitAllDocuments()`, which expands the changed macros
/// in unit test mode.
fn type_text(fixture: &mut TestFixture, text: &str) {
    let hooks = fixture.hooks().clone();
    fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, text)));
    fixture.commit_editor();
    fixture.update_macro_expansions();
}

/// `VfsUtil.saveText(file, VfsUtil.loadText(file).replace(find, replace))` for the project
/// file at `path`.
fn replace_in_file(
    fixture: &TestFixture,
    project: &TestProject,
    path: &str,
    find: &str,
    replace: &str,
) {
    let db = fixture.db();
    let file = project.file(fixture.vfs(), path);
    let text = db.file_text(file).expect("the file has a text");
    let mut change = Change::new();
    change.set_file_text(project.path(path), text.replace(find, replace));
    db.apply_change(change).expect("the file is saved");
    fixture.update_macro_expansions();
}

/// `stubChildrenOfType<RsMacroCall>()` of the file with the macro calls in their expansions.
fn collect_macros(db: &RoverDb, file: &RsFile) -> Vec<PsiNode<RsMacroCall>> {
    file.psi_node()
        .stub_children_of_type::<PsiNode<RsMacroCall>>(db)
        .into_iter()
        .flat_map(|macro_call| {
            let calls = macro_call
                .expansion(db)
                .map(|expansion| {
                    expansion
                        .elements()
                        .iter()
                        .flat_map(|it| {
                            it.stub_descendants_of_type_or_self::<PsiNode<RsMacroCall>>(db)
                        })
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            std::iter::once(macro_call).chain(calls)
        })
        .collect()
}

/// The time stamps of the expansion files of `calls` by the names of the called macros.
#[track_caller]
fn collect_stamps(db: &RoverDb, calls: &[PsiNode<RsMacroCall>]) -> IndexMap<String, u64> {
    let fs = MacroExpansionFileSystem::get_instance(db);
    calls
        .iter()
        .map(|call| {
            let name = call.macro_name(db).to_string();
            let expansion = call
                .expansion(db)
                .unwrap_or_else(|| panic!("failed to expand macro {name}!"));
            assert!(
                !expansion.elements().is_empty(),
                "Macro expanded to empty {name}!"
            );
            let path = expansion
                .file
                .path(db)
                .unwrap_or_else(|| panic!("the expansion of {name} is not stored in a file"));
            let time_stamp = fs
                .timestamp(path.as_str())
                .unwrap_or_else(|| panic!("the expansion file of {name} does not exist"));
            (name, time_stamp)
        })
        .collect()
}

/// Counts the entries to dumb mode, `HeavyProcessLatch` indexing operations.
struct DumbModeCounter(Arc<AtomicUsize>);

impl DumbModeCounter {
    fn new(db: &RoverDb) -> DumbModeCounter {
        let count = Arc::new(AtomicUsize::new(0));
        db.events().subscribe::<DumbModeChanged>({
            let count = count.clone();
            move |event| {
                if event.is_dumb {
                    count.fetch_add(1, Ordering::Relaxed);
                }
            }
        });
        DumbModeCounter(count)
    }

    #[track_caller]
    fn check_dumb_mode_was_not_entered(&self) {
        let count = self.0.load(Ordering::Relaxed);
        assert!(
            count == 0,
            "Expected Dumb Mode is not entered, actually Dumb Mode has been entered {count} time(s)"
        );
    }
}

fn changed_stamps(old: &IndexMap<String, u64>, new: &IndexMap<String, u64>) -> Vec<String> {
    new.iter()
        .filter(|(name, stamp)| old.get(*name) != Some(stamp))
        .map(|(name, _)| name.clone())
        .collect()
}

fn open_file(fixture: &TestFixture, file: FileId) -> RsFile {
    RsFile::from_file_id(fixture.db(), file).expect("a Rust file")
}

fn check_re_expanded(
    ctx: &MethodContext<'_>,
    action: impl Fn(&mut TestFixture),
    code: &str,
    names: &[&str],
    allow_dumb_mode: bool,
) {
    ctx.run(|fixture| {
        let main = fixture.inline_main(&trim_indent(code));
        assert!(
            code.contains("/*caret*/") || code.contains("<caret>"),
            "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
        );
        let old_stamps = collect_stamps(
            fixture.db(),
            &collect_macros(fixture.db(), &open_file(fixture, main)),
        );
        let dumb_mode_counter = DumbModeCounter::new(fixture.db());
        action(fixture);
        let file = open_file(fixture, fixture.file_id());
        let new_stamps = collect_stamps(fixture.db(), &collect_macros(fixture.db(), &file));
        let changed = changed_stamps(&old_stamps, &new_stamps);
        assert!(
            changed == names,
            "Expected to re-expand {names:?}, re-expanded {changed:?} instead"
        );
        if !allow_dumb_mode {
            dumb_mode_counter.check_dumb_mode_was_not_entered();
        }
    });
}

fn check_re_expanded_tree(
    ctx: &MethodContext<'_>,
    action: impl Fn(&TestFixture, &TestProject),
    code: &str,
    names: &[&str],
    allow_dumb_mode: bool,
) {
    ctx.run(|fixture| {
        let project = fixture.create_file_tree(&file_tree_from_text(code));
        let main = project.file(fixture.vfs(), "main.rs");
        fixture.check_ast_not_loaded(|path| path.is_macro());
        let old_stamps = collect_stamps(
            fixture.db(),
            &collect_macros(fixture.db(), &open_file(fixture, main)),
        );
        let dumb_mode_counter = DumbModeCounter::new(fixture.db());
        action(fixture, &project);
        let file = open_file(fixture, main);
        assert!(file.stub(fixture.db()).is_some());
        let new_stamps = collect_stamps(fixture.db(), &collect_macros(fixture.db(), &file));
        let changed = changed_stamps(&old_stamps, &new_stamps);
        assert!(
            changed == names,
            "Expected to re-expand {names:?}, re-expanded {changed:?} instead"
        );
        if !allow_dumb_mode {
            dumb_mode_counter.check_dumb_mode_was_not_entered();
        }
    });
}

fn check_expansion_after_action(
    ctx: &MethodContext<'_>,
    action: impl Fn(&mut TestFixture),
    code: &str,
    expected_expansions: &[&str],
) {
    ctx.run(|fixture| {
        fixture.inline_main(code);
        action(fixture);
        let expected: Vec<_> = expected_expansions.iter().map(|it| (*it, None)).collect();
        check_all_macro_expansions_in_file(fixture, &expected);
    });
}

fn test_edit_call(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        |f| type_text(f, "a"),
        r#"
        macro_rules! foo { ($ i:ident) => { mod $ i {} } }
        macro_rules! bar { ($ i:ident) => { mod $ i {} } }
        foo!(a/*caret*/);
        bar!(b);
    "#,
        &["foo"],
        false,
    );
}

fn test_edit_def_1(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        |f| type_text(f, "a"),
        r#"
        macro_rules! foo { ($ i:ident) => { mod $ i {/*caret*/} } }
        macro_rules! bar { ($ i:ident) => { mod $ i {} } }
        foo!(a);
        bar!(b);
    "#,
        &["foo"],
        false,
    );
}

fn test_edit_def_2(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        |f| type_text(f, "a"),
        r#"
        macro_rules! foo { ($ i:ident) => { mod $ i {/*caret*/} } }
        macro_rules! bar { ($ i:ident) => { mod $ i {} } }
        macro_rules! if_std { ($ i:item) => { $ i } }
        foo!(a);
        if_std! { if_std! { if_std! { foo!(b); } } }
        bar!(b);
    "#,
        &["foo"],
        false,
    );
}

fn test_edit_def_3(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        |f| type_text(f, "a"),
        r#"
        macro_rules! foo { ($ i:ident) => { mod $ i {} } }
        macro_rules! bar { () => { foo!(a/*caret*/); } }
        bar!();
    "#,
        &["bar", "foo"],
        false,
    );
}

fn test_edit_def_4(ctx: &MethodContext<'_>) {
    check_re_expanded(
        ctx,
        |f| type_text(f, "a"),
        r#"
        macro_rules! foo { () => { mod a/*caret*/ {} } }
        macro_rules! bar { () => { foo!(); } }
        bar!();
    "#,
        &["foo"],
        false,
    );
}

fn test_stub_call_1(ctx: &MethodContext<'_>) {
    check_re_expanded_tree(
        ctx,
        |f, p| replace_in_file(f, p, "main.rs", "aaa", "aab"),
        r#"
    //- main.rs
        macro_rules! foo { ($ i:ident) => { mod $ i {} } }
        macro_rules! bar { ($ i:ident) => { mod $ i {} } }
        foo!(aaa);
        bar!(bbb);
    "#,
        &["foo"],
        false,
    );
}

fn test_stub_call_2(ctx: &MethodContext<'_>) {
    check_re_expanded_tree(
        ctx,
        |f, p| replace_in_file(f, p, "main.rs", "//", ""),
        r#"
    //- main.rs
        macro_rules! foo { ($ i:ident) => { mod $ i {} } }
        macro_rules! bar { ($ i:ident) => { mod $ i {} } }
        foo!(aaa);
        //bar!(bbb);
    "#,
        &["bar"],
        true,
    );
}

fn test_add_a_call(ctx: &MethodContext<'_>) {
    check_expansion_after_action(
        ctx,
        |f| type_text(f, "\u{8}\u{8}\u{8}"),
        r#"
        macro_rules! foo {
            () => { mod foo {} }
        }
        // /*caret*/foo!();
    "#,
        &["
        mod foo {}
    "],
    );
}

fn test_add_a_second_call_1(ctx: &MethodContext<'_>) {
    check_expansion_after_action(
        ctx,
        |f| type_text(f, "foo!(bar);"),
        r#"
        macro_rules! foo {
            () => { mod foo {} }
            ($ i:ident) => { mod $ i {} }
        }
        foo!();
        /*caret*/
    "#,
        &[
            "
        mod foo {}
    ",
            "
        mod bar {}
    ",
        ],
    );
}

fn test_add_a_second_call_2(ctx: &MethodContext<'_>) {
    check_expansion_after_action(
        ctx,
        |f| type_text(f, "\u{8}\u{8}\u{8}"),
        r#"
        macro_rules! foo {
            () => { mod foo {} }
            ($ i:ident) => { mod $ i {} }
        }
        foo!();
        // /*caret*/foo!(bar);
    "#,
        &[
            "
        mod foo {}
    ",
            "
        mod bar {}
    ",
        ],
    );
}

fn test_remove_a_macro(ctx: &MethodContext<'_>) {
    check_expansion_after_action(
        ctx,
        |f| type_text(f, "//"),
        r#"
        macro_rules! foo {
            () => { mod foobar {} }
            ($ i:ident) => { mod $ i {} }
        }
        /*caret*/foo!();
        foo!(a);
    "#,
        &["
        mod a {}
    "],
    );
}

fn test_edit_save_reload_document(ctx: &MethodContext<'_>) {
    check_expansion_after_action(
        ctx,
        |f| {
            type_text(f, "\u{8}\u{8}\u{8}");

            // `saveAllDocuments()` and `reloadFromDisk(document)`: committing the editor saved
            // its text, the reloaded document is the file text.
            let db = f.db().clone();
            let saved = db.file_text(f.file_id()).expect("the file has a text");
            f.configure_by_text_named("main.rs", &saved);

            let file = open_file(f, f.file_id());
            for call in file
                .psi_node()
                .children_of_type::<PsiNode<RsMacroCall>>(&db)
            {
                call.expansion(&db);
            }
        },
        r#"
        macro_rules! foo {
            () => { mod foo {} }
            ($ i:ident) => { mod $ i {} }
        }
        // /*caret*/fn foobar(){}fn foobar(){}fn foobar(){}

        foo!();
        foo!(bar);
    "#,
        &[
            "
        mod foo {}
    ",
            "
        mod bar {}
    ",
        ],
    );
}

fn test_add_1st_macro_to_expansion(ctx: &MethodContext<'_>) {
    check_expansion_after_action(
        ctx,
        |f| {
            type_text(
                f,
                "\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}\u{8}foo!{struct S;}",
            )
        },
        r#"
        macro_rules! foo {
            ($($ i:item)*) => { $($ i)* };
        }

        foo! {
            struct S;/*caret*/
        }
    "#,
        &["
        struct S;
    "],
    );
}

fn test_add_2nd_macro_to_expansion(ctx: &MethodContext<'_>) {
    check_expansion_after_action(
        ctx,
        |f| type_text(f, "foo!{struct S3;}"),
        r#"
        macro_rules! foo {
            ($($ i:item)*) => { $($ i)* };
        }

        foo! {
            struct S1;
            foo!{struct S2;}
            /*caret*/
        }
    "#,
        &["
        struct S1;
        struct S2;
        struct S3;
    "],
    );
}

fn test_a_macro_change_that_leaves_the_first_2_letters_of_mixhash_the_same_as_before_the_change(
    ctx: &MethodContext<'_>,
) {
    check_re_expanded(
        ctx,
        |f| type_text(f, "\u{8}"),
        r#"
        macro_rules! foo {
            ($l:literal) => {fn foo() { $l; }};
        }
        foo!(18/*caret*/);
    "#,
        &["foo"],
        false,
    );
}

fn test_macro_call_inside_an_impl_is_expanded_using_a_stub(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.inline_main(&trim_indent(
            "
            macro_rules! foo {
                () => { fn bar(&self) {} };
            }
            struct S;
            impl S {
                foo!();
            }
        ",
        ));
        let db = fixture.db().clone();
        let file = open_file(fixture, fixture.file_id());

        let macro_calls = file
            .psi_node()
            .descendants_of_type::<PsiNode<RsMacroCall>>(&db);
        let [macro_call] = macro_calls.as_slice() else {
            panic!("expected a single macro call, got {macro_calls:?}");
        };
        let parent = macro_call.parent(&db);
        assert!(
            parent
                .as_ref()
                .is_some_and(|it| it.kind() == SyntaxKind::MEMBERS),
            "{parent:?}"
        );
        let expansion = macro_call
            .expansion(&db)
            .expect("The macro has not been expanded");
        let expansion_file = expansion
            .file
            .file_id()
            .expect("the expansion is stored in a file");
        // `expansion.file.stub != null`: the syntax tree of the expansion file is not loaded.
        assert!(
            db.loaded_rust_syntax(expansion_file).is_none(),
            "The macro expansion does not use a stub"
        );
        let elements = expansion.elements();
        let [expanded_element] = elements.as_slice() else {
            panic!("expected a single expanded element, got {elements:?}");
        };
        let expanded_element: PsiNode<RsNode> = expanded_element.psi();
        assert!(expanded_element.cast::<RsFunction>().is_some());
        assert!(expanded_element.is_stub_based());
        assert!(expanded_element.stub(&db).is_some());

        // Switch to AST
        expanded_element.syntax(&db);

        assert!(expanded_element.loaded_syntax(&db).is_some());
        assert!(db.loaded_rust_syntax(expansion_file).is_some());
    });
}
