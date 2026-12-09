//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/inspections/RsDetachedFileInspectionTest.kt

use rover_core::psi::element::PsiElement;
use rover_core::psi::ext::{RsElementExt, RsReferenceElement};
use rover_core::psi::rs_file::RsFile;
use rover_ide::fixes::attach_file_to_module_fix::with_mock_module_attach_selector;
use rover_syntax::generated::nodes::{RsFunction, RsPath};
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::{HighlightFlags, RsAnnotationTestBase, annotation_to_marker};
use rover_test_harness::hooks::{HighlightRequest, expect_hook};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, MethodContext, Unsupported};
use rover_test_harness::markers::{
    HighlightCheck, STANDARD_HIGHLIGHT_TAGS, parse_highlighting, replace_caret_marker,
};
use rover_test_harness::register_ported;
use smol_str::SmolStr;

use crate::psi_util::find_element_in_editor;

const INSPECTION: &str = "RsDetachedFileInspection";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "RsDetachedFileInspectionTest",
        "checkFixWithMultipleModules",
        check_fix_with_multiple_modules,
    );
    register_ported!(
        runner,
        "RsDetachedFileInspectionTest",
        [test_code_insight_after_attach, test_reload_project_fix]
    );
}

/// `checkFixWithMultipleModules(before, after, moduleName)`: `checkFixByFileTree` of the fix
/// "Attach file to a module" with the module named `moduleName` selected.
fn check_fix_with_multiple_modules(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (before, after, module_name) = (call.string(0)?, call.string(1)?, call.string(2)?);
    let base = RsAnnotationTestBase::with_inspection(INSPECTION)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    base.run(|fixture| {
        let db = fixture.db().clone();
        let module_name = module_name.to_owned();
        let selector = move |_: &RsFile, modules: &[RsFile]| {
            modules
                .iter()
                .find(|it| it.name(&db).as_deref() == Some(module_name.as_str()))
                .cloned()
        };
        with_mock_module_attach_selector(Box::new(selector), || {
            base.fix_by_file_tree(
                fixture,
                "Attach file to a module",
                before,
                after,
                HighlightFlags::default(),
                true,
            );
        });
    });
    Ok(())
}

fn request(fixture: &TestFixture) -> HighlightRequest {
    let mut request = fixture.highlight_request();
    request.inspections.push(SmolStr::new(INSPECTION));
    request
}

fn available_intentions(fixture: &mut TestFixture) -> Vec<String> {
    let hooks = fixture.hooks().clone();
    let request = request(fixture);
    fixture.with_editor(|db, editor| expect_hook(hooks.available_intentions(db, editor, &request)))
}

/// `myFixture.findSingleIntention(hint)` followed by `launchAction`.
#[track_caller]
fn launch_single_intention(fixture: &mut TestFixture, hint: &str) {
    find_single_intention(fixture, hint);
    let hooks = fixture.hooks().clone();
    let request = request(fixture);
    fixture
        .with_editor(|db, editor| expect_hook(hooks.apply_intention(db, editor, &request, hint)));
}

/// `myFixture.findSingleIntention(hint)`: exactly one available intention has the text `hint`.
#[track_caller]
fn find_single_intention(fixture: &mut TestFixture, hint: &str) {
    let available = available_intentions(fixture);
    let matching = available.iter().filter(|it| *it == hint).count();
    assert!(
        matching == 1,
        "\"{hint}\" not in {available:?}, or there are several of them"
    );
}

/// `checkFixByFileTreeWithoutHighlighting(fixName, before, after, preview = null)` followed
/// by checks of the code insight in the attached file.
fn test_code_insight_after_attach(ctx: &MethodContext<'_>) {
    let before = r#"
    //- lib.rs
        fn func() {}
    //- foo.rs
        fn main() {
            super::func();
        }        //^
    "#;
    let after = r#"
    //- lib.rs
        mod foo;

        fn func() {}
    //- foo.rs
        fn main() {
            super::func();
        }        //^
    "#;
    ctx.run(|fixture| {
        // `stubOnly` filters the files highlighting may load, and there is no highlighting.
        fixture.configure_by_file_tree(before);
        launch_single_intention(fixture, "Attach file to lib.rs");
        fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));

        let db = fixture.db().clone();
        let path = find_element_in_editor::<RsPath>(fixture);
        let target = path
            .reference(&db)
            .and_then(|it| it.resolve(&db))
            .expect("the path is resolved");
        assert!(
            target.psi().cast::<RsFunction>().is_some(),
            "the path resolves to {target:?}"
        );
        assert_eq!(
            path.upcast().containing_crate(&db).id(),
            target.containing_crate(&db).id()
        );
        let available = available_intentions(fixture);
        assert!(
            !available
                .iter()
                .any(|it| it.starts_with("Attach file to lib.rs")),
            "unexpected intentions {available:?}"
        );
    });
}

/// Every file of a package without targets has the detached file warning with a fix reloading
/// the project.
fn test_reload_project_fix(ctx: &MethodContext<'_>) {
    let tree = file_tree_from_text(
        r#"
        //- src/lib.rs
            <warning descr="File is not included in module tree, analysis is not available">fn fun() {}</warning>
        //- src/main.rs
            <warning descr="File is not included in module tree, analysis is not available">fn main() {}</warning>
        //- src/bin/additional_binary.rs
            <warning descr="File is not included in module tree, analysis is not available">fn main() {}</warning>
        //- tests/test.rs
            <warning descr="File is not included in module tree, analysis is not available">fn test_fn() {}</warning>
        //- examples/example.rs
            <warning descr="File is not included in module tree, analysis is not available">fn main() {}</warning>
        //- benches/bench.rs
            <warning descr="File is not included in module tree, analysis is not available">fn bench_fn() {}</warning>
        //- build.rs
            <warning descr="File is not included in module tree, analysis is not available">fn main() {}</warning>
        "#,
    );
    ctx.run(|fixture| {
        let project = fixture.create_file_tree(&tree);
        for path in &project.files {
            test_highlighting(fixture, path);
            find_single_intention(fixture, "Reload project");
        }
    });
}

/// `myFixture.testHighlighting(true, true, true, file)`: opens the file and compares its
/// highlighting with its markup, which is removed from the file first.
#[track_caller]
fn test_highlighting(fixture: &mut TestFixture, relative: &str) {
    fixture.configure_from_temp_project_file(relative);
    let expected = parse_highlighting(&fixture.file_text(), STANDARD_HIGHLIGHT_TAGS);
    fixture.write_file(relative, &expected.text);
    fixture.configure_from_temp_project_file(relative);
    let annotations = expect_hook(fixture.hooks().highlight(
        fixture.db(),
        fixture.file_id(),
        &request(fixture),
    ));
    let actual: Vec<_> = annotations.iter().map(annotation_to_marker).collect();
    let check = HighlightCheck {
        check_warnings: true,
        check_infos: true,
        check_weak_warnings: true,
        ignore_extra_highlighting: false,
        extra_tags: Vec::new(),
    };
    check.assert_matches(&expected, &actual);
}
