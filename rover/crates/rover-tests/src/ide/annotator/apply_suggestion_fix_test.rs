//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/fixes/ApplySuggestionFixTest.kt

use rover_cargo::project::settings::{
    RsExternalLinterProjectSettings, RsExternalLinterProjectSettingsService, SettingsRestoreGuard,
};
use rover_cargo::toolchain::ExternalLinter;
use rover_ide::framework::HighlightSeverity;
use rover_ide::framework::action::{ActionContext, LocalQuickFix};
use rover_test_harness::file_tree::file_tree;
use rover_test_harness::harness::HighlightFlags;
use rover_test_harness::hooks::HighlightRequest;
use rover_test_harness::json_runner::{Arg, Call, CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::toolchain::{RsWithToolchainTestBase, ToolchainFixture};
use rover_test_harness::util::trim_indent;
use smol_str::SmolStr;

use crate::engine::EXTERNAL_LINTER_PASS;

const CLASS: &str = "ApplySuggestionFixTest";

const FILE_PATH: &str = "src/lib.rs";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkFixByText", check_fix_by_text);
    runner.register(CLASS, "checkFixIsUnavailable", check_fix_is_unavailable);
}

/// `checkFixByText(before, after, fixName = null, externalLinter = ExternalLinter.DEFAULT)`.
fn check_fix_by_text(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let before = call.string(0)?;
    let after = call.string(1)?;
    let fix_name = call
        .named("fixName")
        .and_then(Arg::as_str)
        .or_else(|| call.optional_string(2));
    let external_linter = external_linter(call)?;
    RsWithToolchainTestBase::new(ctx.base()).run(|f| {
        let _settings = set_up(f);
        let (_linter, fixes) = quick_fixes(f, before, fix_name, external_linter);
        // BACKCOMPAT: Rust ???
        let [action] = fixes.as_slice() else {
            return;
        };
        launch_action(f, action.as_ref());
        f.fixture_mut().check_result(&trim_indent(after));
    });
    Ok(())
}

/// `checkFixIsUnavailable(text, externalLinter = ExternalLinter.DEFAULT)`.
fn check_fix_is_unavailable(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let text = call.string(0)?;
    let external_linter = external_linter(call)?;
    RsWithToolchainTestBase::new(ctx.base()).run(|f| {
        let _settings = set_up(f);
        let (_linter, fixes) = quick_fixes(f, text, None, external_linter);
        assert!(fixes.is_empty(), "Expected no fixes, got: {fixes:?}");
    });
    Ok(())
}

/// The `externalLinter` argument, `ExternalLinter.DEFAULT` when omitted.
fn external_linter(call: &Call) -> Result<ExternalLinter, Unsupported> {
    let Some(arg) = call.named("externalLinter") else {
        return Ok(ExternalLinter::DEFAULT);
    };
    match arg.symbol_name() {
        Some("DEFAULT") => Ok(ExternalLinter::DEFAULT),
        Some("CARGO_CHECK") => Ok(ExternalLinter::CargoCheck),
        Some("CLIPPY") => Ok(ExternalLinter::Clippy),
        _ => Err(Unsupported::new(format!(
            "unknown external linter `{arg:?}`"
        ))),
    }
}

/// `setUp`: the external linter runs on the fly.
fn set_up(f: &ToolchainFixture) -> SettingsRestoreGuard<RsExternalLinterProjectSettings> {
    f.db()
        .service::<RsExternalLinterProjectSettingsService>()
        .modify_temporary(|it| it.run_on_the_fly = true)
}

/// The highlighting passes of `myFixture.checkHighlighting()`: annotators are disabled in tests,
/// the external linter pass is not.
fn request() -> HighlightRequest {
    HighlightRequest {
        annotators: vec![SmolStr::new(EXTERNAL_LINTER_PASS)],
        ..HighlightRequest::default()
    }
}

/// `getQuickFixes(text, fixName, externalLinter)`: the fixes of the highlighting of `src/lib.rs`
/// named `fix_name`, or made by the external linter when no name is given. The returned guard
/// keeps the external linter configured until the end of the test.
#[track_caller]
fn quick_fixes(
    f: &mut ToolchainFixture,
    text: &str,
    fix_name: Option<&str>,
    external_linter: ExternalLinter,
) -> (
    SettingsRestoreGuard<RsExternalLinterProjectSettings>,
    Vec<Box<dyn LocalQuickFix>>,
) {
    let linter = f
        .db()
        .service::<RsExternalLinterProjectSettingsService>()
        .modify_temporary(|it| it.tool = external_linter);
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
            b.file("lib.rs", Some(text));
        });
    }));
    let request = request();
    f.check_highlighting(FILE_PATH, &request, HighlightFlags::WARNINGS);
    let fixes = f
        .do_highlighting(&request, HighlightSeverity::Information)
        .into_iter()
        .flat_map(|it| it.fixes)
        .filter(|fix| match fix_name {
            Some(fix_name) => fix.name() == fix_name,
            None => fix.name().starts_with("External Linter: "),
        })
        .collect();
    (linter, fixes)
}

/// `myFixture.launchAction(action)`: applies the fix in the editor.
#[track_caller]
fn launch_action(f: &mut ToolchainFixture, action: &dyn LocalQuickFix) {
    f.fixture_mut().with_editor(|db, editor| {
        let mut ctx = ActionContext::new(db).with_editor(editor);
        action.apply(&mut ctx);
        if let Err(error) = ctx.commit() {
            panic!("cannot apply `{}`: {error}", action.name());
        }
    });
}
