//! Ported from intellij-rust: src/test/kotlin/org/rustSlowTests/RsExternalLinterPassTest.kt

use super::PortedTest;
use rover_cargo::project::settings::{
    RsExternalLinterProjectSettings, RsExternalLinterProjectSettingsService, SettingsRestoreGuard,
};
use rover_cargo::project::workspace::{FeatureState, PackageFeature, PackageOrigin};
use rover_cargo::toolchain::ExternalLinter;
use rover_ide::annotator::RsExternalLinterUtils;
use rover_ide::framework::{Annotation, HighlightSeverity};
use rover_test_harness::file_tree::file_tree;
use rover_test_harness::fixture::RsTestBase;
use rover_test_harness::harness::HighlightFlags;
use rover_test_harness::hooks::HighlightRequest;
use rover_test_harness::toolchain::{RsWithToolchainTestBase, ToolchainFixture};
use rover_test_harness::util::{single_project, single_workspace, trim_indent, workspace_or_fail};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use super::toolchain_test;
use crate::engine::EXTERNAL_LINTER_PASS;

const CLASS: &str = "RsExternalLinterPassTest";

const TEST_MESSAGE: &str = RsExternalLinterUtils::TEST_MESSAGE;

pub const TESTS: &[PortedTest] = &[
    toolchain_test(
        CLASS,
        "test no errors if everything is ok",
        no_errors_if_everything_is_ok,
    ),
    toolchain_test(CLASS, "test highlights type errors", highlights_type_errors),
    toolchain_test(
        CLASS,
        "test highlights errors from macro",
        highlights_errors_from_macro,
    ),
    toolchain_test(
        CLASS,
        "test highlights errors in tests",
        highlights_errors_in_tests,
    ),
    toolchain_test(
        CLASS,
        "test highlights clippy errors",
        highlights_clippy_errors,
    ),
    toolchain_test(CLASS, "test workspace features", workspace_features),
    toolchain_test(
        CLASS,
        "test highlights from other files do not interfere",
        highlights_from_other_files_do_not_interfere,
    ),
    toolchain_test(
        CLASS,
        "test don't try to highlight non project files",
        don_t_try_to_highlight_non_project_files,
    ),
    toolchain_test(CLASS, "test unique errors", unique_errors),
    toolchain_test(
        CLASS,
        "test add reference to index for compiler errors from index",
        add_reference_to_index_for_compiler_errors_from_index,
    ),
    toolchain_test(
        CLASS,
        "test don't add reference to index for compiler errors not from index",
        don_t_add_reference_to_index_for_compiler_errors_not_from_index,
    ),
    toolchain_test(
        CLASS,
        "test handle hyperlinks in errors 1",
        handle_hyperlinks_in_errors_1,
    ),
    toolchain_test(
        CLASS,
        "test handle hyperlinks in errors 2",
        handle_hyperlinks_in_errors_2,
    ),
];

fn no_errors_if_everything_is_ok(base: &RsTestBase) {
    do_test(
        base,
        r#"
        fn main() { println!("Hello, World!"); }
    "#,
        ExternalLinter::DEFAULT,
    );
}

fn highlights_type_errors(base: &RsTestBase) {
    do_test(
        base,
        &format!(
            r#"
        struct X; struct Y;
        fn main() {{
            let _: X = <error descr="{TEST_MESSAGE}">Y</error>;
        }}
    "#
        ),
        ExternalLinter::DEFAULT,
    );
}

fn highlights_errors_from_macro(base: &RsTestBase) {
    do_test(
        base,
        &format!(
            r#"
        fn main() {{
            let mut x = 42;
            let r = &mut x;
            <error descr="{TEST_MESSAGE}">dbg!(x)</error>;
            dbg!(r);
        }}
    "#
        ),
        ExternalLinter::DEFAULT,
    );
}

fn highlights_errors_in_tests(base: &RsTestBase) {
    do_test(
        base,
        &format!(
            r#"
        fn main() {{}}

        #[test]
        fn test() {{
            let x: i32 = <error descr="{TEST_MESSAGE}">0.0</error>;
        }}
    "#
        ),
        ExternalLinter::DEFAULT,
    );
}

fn highlights_clippy_errors(base: &RsTestBase) {
    do_test(
        base,
        &format!(
            r#"
        fn main() {{
            <weak_warning descr="{TEST_MESSAGE}">if true {{ true }} else {{ false }}</weak_warning>;
        }}
    "#
        ),
        ExternalLinter::Clippy,
    );
}

fn workspace_features(base: &RsTestBase) {
    do_test(
        base,
        &format!(
            r#"
        fn main() {{}}

        #[cfg(feature = "enabled_feature")]
        fn foo() {{
            let x: i32 = <error descr="{TEST_MESSAGE}">0.0</error>;
        }}

        #[cfg(feature = "disabled_feature")]
        fn foo() {{
            let x: i32 = 0.0;
        }}
    "#
        ),
        ExternalLinter::DEFAULT,
    );
}

fn highlights_from_other_files_do_not_interfere(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let _settings = run_on_the_fly(f);
        f.create(&file_tree(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "hello"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.rust("main.rs", "mod foo; fn main() {}");
                b.rust(
                    "foo.rs",
                    r#"
                    struct X; struct Y;
                    fn foo() {
                        let _: X = Y;
                    }
                "#,
                );
            });
        }));
        f.open_file_in_editor("src/main.rs");
        let highlights = f.do_highlighting(&request(), HighlightSeverity::WeakWarning);
        assert!(
            highlights.is_empty(),
            "Did not expect any highlights, got:\n{highlights:?}"
        );
    });
}

fn don_t_try_to_highlight_non_project_files(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let _settings = run_on_the_fly(f);
        f.create(&file_tree(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "hello"
                version = "0.1.0"
                authors = []

                [dependencies]
                rand = "0.3.15"
            "#,
            );
            b.dir("src", |b| {
                b.rust(
                    "lib.rs",
                    r#"
                    extern crate rand;

                    fn foo() {
                        let a: i32 = "
                        ";
                    }
                "#,
                );
            });
        }));
        let path = single_workspace(f.cargo_projects())
            .find_package_by_name("rand", None)
            .map(|it| it.content_root().join("src/lib.rs"))
            .filter(|it| f.db().vfs().find_file(it).is_some())
            .unwrap_or_else(|| panic!("Can't find 'src/lib.rs' in 'rand' library"));
        f.open_path_in_editor(&path);
        let highlights = f.do_highlighting(&request(), HighlightSeverity::Error);
        assert!(
            highlights.is_empty(),
            "Did not expect any highlights, got:\n{highlights:?}"
        );
    });
}

// https://github.com/intellij-rust/intellij-rust/issues/2503
fn unique_errors(base: &RsTestBase) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let _settings = run_on_the_fly(f);
        f.create(&file_tree(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "hello"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.file(
                    "main.rs",
                    Some(
                        r#"
                    fn main() {
                        for x in "xs" {}
                    }
                "#,
                    ),
                );
            });
        }));
        f.open_file_in_editor("src/main.rs");
        let highlights: Vec<Annotation> = f
            .do_highlighting(&request(), HighlightSeverity::Error)
            .into_iter()
            .filter(|it| it.message.as_deref() == Some(TEST_MESSAGE))
            .collect();
        assert!(
            highlights.len() == 1,
            "Expected only one error highlights from `RsExternalLinterPass`, got:\n{highlights:?}"
        );
    });
}

fn add_reference_to_index_for_compiler_errors_from_index(base: &RsTestBase) {
    check_tooltip(
        base,
        r#"
        fn main() {
            let _: () = 0;
        }
    "#,
        r#"
        mismatched types [<a href="https://doc.rust-lang.org/error-index.html#E0308">E0308</a>]<br>expected `()`, found integer
    "#,
        ExternalLinter::DEFAULT,
    );
}

fn don_t_add_reference_to_index_for_compiler_errors_not_from_index(base: &RsTestBase) {
    check_tooltip(
        base,
        r#"
        fn main() {
            let x = ();
        }
    "#,
        r#"
        unused variable: `x`
        Note: `#[warn(unused_variables)]` on by default
        Help: if this is intentional, prefix it with an underscore
    "#,
        ExternalLinter::DEFAULT,
    );
}

fn handle_hyperlinks_in_errors_1(base: &RsTestBase) {
    check_tooltip(
        base,
        r#"
        #![deny(clippy::unwrap_used)]
        fn main() {
            let x = Some(());
            x.unwrap()
        }
    "#,
        r#"
        used `unwrap()` on `an Option` value
        Note: the lint level is defined here
        Help: if you don't want to handle the `None` case gracefully, consider using `expect()` to provide a better panic message
        Help: for further information visit <a href='https://rust-lang.github.io/rust-clippy/master/index.html#unwrap_used'>https://rust-lang.github.io/rust-clippy/master/index.html#unwrap_used</a>
    "#,
        ExternalLinter::Clippy,
    );
}

fn handle_hyperlinks_in_errors_2(base: &RsTestBase) {
    check_tooltip(
        base,
        r#"
        #![deny(clippy::unwrap_used)]
        fn main() {
            let x = Some(());
            x.unwrap()
        }
    "#,
        r#"
        used `unwrap()` on an `Option` value
        Help: if you don't want to handle the `None` case gracefully, consider using `expect()` to provide a better panic message
        Help: for further information visit <a href='https://rust-lang.github.io/rust-clippy/master/index.html#unwrap_used'>https://rust-lang.github.io/rust-clippy/master/index.html#unwrap_used</a>
        Note: the lint level is defined here
    "#,
        ExternalLinter::Clippy,
    );
}

/// The external linter settings with `runOnTheFly` enabled, as `setUp` does.
fn run_on_the_fly(f: &ToolchainFixture) -> SettingsRestoreGuard<RsExternalLinterProjectSettings> {
    f.db()
        .service::<RsExternalLinterProjectSettingsService>()
        .modify_temporary(|it| it.run_on_the_fly = true)
}

fn use_external_linter(
    f: &ToolchainFixture,
    external_linter: ExternalLinter,
) -> SettingsRestoreGuard<RsExternalLinterProjectSettings> {
    f.db()
        .service::<RsExternalLinterProjectSettingsService>()
        .modify_temporary(|it| it.tool = external_linter)
}

/// The highlighting passes of `myFixture.doHighlighting()`: annotators are disabled in tests,
/// the external linter pass is not.
fn request() -> HighlightRequest {
    HighlightRequest {
        annotators: vec![SmolStr::new(EXTERNAL_LINTER_PASS)],
        ..HighlightRequest::default()
    }
}

fn do_test(base: &RsTestBase, main_rs: &str, external_linter: ExternalLinter) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let _settings = run_on_the_fly(f);
        let _linter = use_external_linter(f, external_linter);
        f.create(&file_tree(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "hello"
                version = "0.1.0"
                authors = []

                [features]
                disabled_feature = []
                enabled_feature = []
                enabled2_feature = []
            "#,
            );
            b.dir("src", |b| {
                b.file("main.rs", Some(main_rs));
            });
        }));
        let cargo_project = single_project(f.cargo_projects());
        let workspace = workspace_or_fail(&cargo_project);
        let mut packages = workspace
            .packages()
            .filter(|it| it.origin() == PackageOrigin::Workspace);
        let pkg = match (packages.next(), packages.next()) {
            (Some(pkg), None) => pkg,
            _ => panic!("Expected a single workspace package"),
        };
        f.cargo_projects().modify_features(
            &cargo_project,
            &FxHashSet::from_iter([PackageFeature::new(pkg, "disabled_feature")]),
            FeatureState::Disabled,
        );
        f.check_highlighting("src/main.rs", &request(), HighlightFlags::WARNINGS);
    });
}

// BACKCOMPAT: 2021.1. Use `tooltip` attribute instead
fn check_tooltip(base: &RsTestBase, main_rs: &str, tooltip: &str, external_linter: ExternalLinter) {
    RsWithToolchainTestBase::new(base.clone()).run(|f| {
        let _settings = run_on_the_fly(f);
        let _linter = use_external_linter(f, external_linter);
        f.create(&file_tree(|b| {
            b.toml(
                "Cargo.toml",
                r#"
                [package]
                name = "hello"
                version = "0.1.0"
                authors = []
            "#,
            );
            b.dir("src", |b| {
                b.file("main.rs", Some(main_rs));
            });
        }));
        f.open_file_in_editor("src/main.rs");
        let highlights: Vec<Annotation> = f
            .do_highlighting(&request(), HighlightSeverity::WeakWarning)
            .into_iter()
            .filter(|it| it.message.as_deref() == Some(TEST_MESSAGE))
            .collect();
        let [highlight] = highlights.as_slice() else {
            panic!("Expected a single highlight of the external linter, got:\n{highlights:?}");
        };
        // Since 2023.2 `highlight.toolTip` is always wrapped into `html` tag
        let tool_tip = highlight.tooltip.as_deref().map(strip_html);
        assert_eq!(Some(trim_indent(tooltip).replace('\n', "<br>")), tool_tip);
    });
}

/// `XmlStringUtil.stripHtml`: the text without its `<html>` and `<body>` wrappers.
fn strip_html(text: &str) -> String {
    let mut text = text;
    for (prefix, suffix) in [("<html>", "</html>"), ("<body>", "</body>")] {
        if let Some(inner) = text
            .strip_prefix(prefix)
            .and_then(|it| it.strip_suffix(suffix))
        {
            text = inner;
        }
    }
    text.to_owned()
}
