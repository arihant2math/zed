//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsOutOfScopeItemsCompletionTest.kt

use std::sync::Arc;

use parking_lot::RwLock;
use rover_base::settings::RsCodeInsightSettings;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::RsCompletionTestBase;
use rover_test_harness::hooks::{CompletionOutcome, CompletionVariant, expect_hook};
use rover_test_harness::json_runner::{
    Call, CorpusRunner, DriverContext, MethodContext, Unsupported,
};
use rover_test_harness::register_ported;

const CLASS: &str = "RsOutOfScopeItemsCompletionTest";

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsOutOfScopeItemsCompletionTest",
        [test_show_all_re_exports_of_single_item]
    );
    for callee in [
        "doTestByText",
        "doTestByFileTree",
        "doTestContainsCompletion",
        "doTestNoCompletion",
    ] {
        runner.register(CLASS, callee, do_test_driver);
    }
}

/// The `suggestOutOfScopeItems` and `importOutOfScopeItems` arguments of the test helpers,
/// `true` by default, following the `index` positional arguments before them.
fn out_of_scope_settings(call: &Call, index: usize) -> Result<(bool, bool), Unsupported> {
    let positional = call.positional();
    let flag = |name: &str, position: usize| match call
        .named(name)
        .or_else(|| positional.get(position).copied())
    {
        Some(arg) => arg.as_bool().ok_or_else(|| {
            Unsupported::new(format!("`{}` has a non-literal `{name}`", call.callee))
        }),
        None => Ok(true),
    };
    Ok((
        flag("suggestOutOfScopeItems", index)?,
        flag("importOutOfScopeItems", index + 1)?,
    ))
}

/// `doTestByText`, `doTestByFileTree`, `doTestContainsCompletion` and `doTestNoCompletion`:
/// the completion checks of `RsCompletionTestBase` run `withOutOfScopeSettings`.
fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let settings_index = match call.callee.as_str() {
        "doTestNoCompletion" => 1,
        _ => 2,
    };
    let (suggest_out_of_scope_items, import_out_of_scope_items) =
        out_of_scope_settings(call, settings_index)?;
    let mut config = ctx.config.clone();
    config
        .set_up
        .push(Arc::new(move |fixture: &mut TestFixture| {
            let mut settings = fixture.code_insight_settings().write();
            settings.suggest_out_of_scope_items = suggest_out_of_scope_items;
            settings.import_out_of_scope_items = import_out_of_scope_items;
        }));
    let base = RsCompletionTestBase::new()
        .with_config(config)
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "doTestByText" => base.do_single_completion(call.string(0)?, call.string(1)?),
        "doTestByFileTree" => base.do_single_completion_by_tree(
            &file_tree_from_text(call.string(0)?),
            call.string(1)?,
            true,
        ),
        "doTestContainsCompletion" => {
            base.check_contains_completion(&[call.string(0)?], call.string(1)?)
        }
        "doTestNoCompletion" => base.check_no_completion(call.string(0)?),
        other => {
            return Err(Unsupported::new(format!(
                "no out of scope completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `withOutOfScopeSettings(suggestOutOfScopeItems, importOutOfScopeItems) { ... }`.
fn with_out_of_scope_settings(
    fixture: &mut TestFixture,
    suggest_out_of_scope_items: bool,
    import_out_of_scope_items: bool,
    action: impl FnOnce(&mut TestFixture),
) {
    let settings = fixture.code_insight_settings().clone();
    let (suggest_initial_value, import_initial_value) = {
        let mut settings = settings.write();
        let initial = (
            settings.suggest_out_of_scope_items,
            settings.import_out_of_scope_items,
        );
        settings.suggest_out_of_scope_items = suggest_out_of_scope_items;
        settings.import_out_of_scope_items = import_out_of_scope_items;
        initial
    };
    struct Restore<'a>(&'a RwLock<RsCodeInsightSettings>, bool, bool);
    impl Drop for Restore<'_> {
        fn drop(&mut self) {
            let mut settings = self.0.write();
            settings.suggest_out_of_scope_items = self.1;
            settings.import_out_of_scope_items = self.2;
        }
    }
    let _restore = Restore(&settings, suggest_initial_value, import_initial_value);
    action(fixture);
}

/// `checkContainsCompletionByFileTree(variants, code, render)`.
#[track_caller]
fn check_contains_completion_by_file_tree(
    fixture: &mut TestFixture,
    variants: &[&str],
    code: &str,
    render: impl Fn(&CompletionVariant) -> String,
) {
    fixture.create_and_open_file_with_caret_marker(&file_tree_from_text(code));
    let hooks = fixture.hooks().clone();
    let outcome =
        fixture.with_editor(|db, editor| expect_hook(hooks.complete(db, editor, 1, true)));
    let CompletionOutcome::Lookup(lookups) = outcome else {
        panic!("Expected completions that contain {variants:?}, but no completions found");
    };
    for variant in variants {
        if lookups.iter().all(|it| render(it) != *variant) {
            panic!(
                "Expected completions that contain {variant}, but got {:?}",
                lookups.iter().map(&render).collect::<Vec<_>>()
            );
        }
    }
}

fn test_show_all_re_exports_of_single_item(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        with_out_of_scope_settings(fixture, true, true, |fixture| {
            check_contains_completion_by_file_tree(
                fixture,
                &["Bar (dep_lib_target::Bar)", "Bar (dep_lib_target_2::Bar)"],
                "
                //- trans-common-lib/lib.rs
                pub struct Bar;
                //- dep-lib/lib.rs
                pub use trans_common_lib::Bar;
                //- dep-lib-2/lib.rs
                pub use trans_common_lib::Bar;
                //- lib.rs
                fn foo(x: Ba/*caret*/) {}
            ",
                |it| {
                    format!(
                        "{}{}",
                        it.presentable_text,
                        it.tail_text.as_deref().unwrap_or("null")
                    )
                },
            );
        });
    });
}
