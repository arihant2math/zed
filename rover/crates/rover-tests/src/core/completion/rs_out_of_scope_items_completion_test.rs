//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsOutOfScopeItemsCompletionTest.kt

use parking_lot::RwLock;
use rover_base::settings::RsCodeInsightSettings;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::hooks::{CompletionOutcome, CompletionVariant, expect_hook};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "RsOutOfScopeItemsCompletionTest",
        [test_show_all_re_exports_of_single_item]
    );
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
