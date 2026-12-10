//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/actions/macroExpansion/RsShowMacroExpansionActionsTest.kt

use std::cell::{Cell, RefCell};

use rover_core::macros::errors::GetMacroExpansionError;
use rover_core::psi::element::PsiElement;
use rover_db::RoverDb;
use rover_ide::actions::macro_expansion::{
    MacroExpansionView, MacroExpansionViewDetails, RsShowMacroExpansionActionBase,
};
use rover_ide::framework::Editor;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

const CLASS: &str = "RsShowMacroExpansionActionsTest";

/// An `RsShowMacroExpansionActionBase` recording what it would show instead of showing it.
struct RecordingAction {
    expand_recursively: bool,
    expansion: RefCell<Option<Vec<String>>>,
    failed: Cell<bool>,
}

impl RecordingAction {
    fn new(expand_recursively: bool) -> RecordingAction {
        RecordingAction {
            expand_recursively,
            expansion: RefCell::new(None),
            failed: Cell::new(false),
        }
    }

    /// `action.performForContext(dataContext)` in the editor of `fixture`.
    fn perform(fixture: &mut TestFixture, expand_recursively: bool) -> RecordingAction {
        let action = RecordingAction::new(expand_recursively);
        let db = fixture.db().clone();
        action.perform_for_context(&db, fixture.editor_mut());
        action
    }
}

impl RsShowMacroExpansionActionBase for RecordingAction {
    fn expand_recursively(&self) -> bool {
        self.expand_recursively
    }

    fn show_expansion(
        &self,
        db: &RoverDb,
        _editor: &mut Editor,
        expansion_details: MacroExpansionViewDetails,
    ) -> Option<MacroExpansionView> {
        let elements = expansion_details
            .expansion
            .elements()
            .iter()
            .map(|element| element.text(db))
            .collect();
        *self.expansion.borrow_mut() = Some(elements);
        None
    }

    fn show_error(&self, _editor: &mut Editor, _error: GetMacroExpansionError) {
        self.failed.set(true);
    }
}

fn remove_whitespace(text: &str) -> String {
    text.chars().filter(|it| !it.is_whitespace()).collect()
}

/// `testNoExpansionHappens(code)`.
fn test_no_expansion_happens(fixture: &mut TestFixture, code: &str) {
    fixture.inline_main(code);
    let action = RecordingAction::perform(fixture, true);
    if let Some(expansion) = action.expansion.into_inner() {
        panic!(
            "No expansion should be showed, but {} was shown!",
            expansion.join("\n")
        );
    }
}

/// `testMacroExpansion(code, expectedRaw, expandRecursively)`.
fn test_macro_expansion(
    fixture: &mut TestFixture,
    code: &str,
    expected_raw: &str,
    expand_recursively: bool,
) {
    fixture.inline_main(code);
    let action = RecordingAction::perform(fixture, expand_recursively);
    let expansion = action
        .expansion
        .into_inner()
        .expect("lateinit property expansions has not been initialized");
    assert_eq!(
        remove_whitespace(expected_raw),
        remove_whitespace(&expansion.join("\n")),
        "{} expansion went wrong!",
        if expand_recursively {
            "Recursive"
        } else {
            "Single step"
        }
    );
}

/// `testMacroExpansionFail(code, expandRecursively)`.
fn test_macro_expansion_fail(fixture: &mut TestFixture, code: &str, expand_recursively: bool) {
    fixture.inline_main(code);
    let action = RecordingAction::perform(fixture, expand_recursively);
    if let Some(expansion) = action.expansion.into_inner() {
        panic!("Expected expansion fail, but got expansion: `{expansion:?}`");
    }
    assert!(action.failed.get(), "Check failed.");
}

fn expansion_driver(ctx: &DriverContext<'_>, expand_recursively: bool) -> Result<(), Unsupported> {
    let (code, expected) = (ctx.call.string(0)?, ctx.call.string(1)?);
    ctx.base()
        .run(|fixture| test_macro_expansion(fixture, code, expected, expand_recursively));
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "testNoExpansionHappens", |ctx| {
        let code = ctx.call.string(0)?;
        ctx.base()
            .run(|fixture| test_no_expansion_happens(fixture, code));
        Ok(())
    });
    runner.register(CLASS, "testRecursiveExpansion", |ctx| {
        expansion_driver(ctx, true)
    });
    runner.register(CLASS, "testSingleStepExpansion", |ctx| {
        expansion_driver(ctx, false)
    });
    runner.register(CLASS, "testMacroExpansionFail", |ctx| {
        let code = ctx.call.string(0)?;
        let expand_recursively = ctx.call.named_bool("expandRecursively").ok_or_else(|| {
            Unsupported::new("`testMacroExpansionFail` without `expandRecursively`")
        })?;
        ctx.base()
            .run(|fixture| test_macro_expansion_fail(fixture, code, expand_recursively));
        Ok(())
    });
}
