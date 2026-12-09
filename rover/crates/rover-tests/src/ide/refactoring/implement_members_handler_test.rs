//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/implementMembers/ImplementMembersHandlerTest.kt

use rover_base::openapiext::TestmarkPred;
use rover_ide::refactoring::implement_members::implement_members_handler::ImplementMembersMarks;
use rover_test_harness::fixture::TestFixture;
use rover_test_harness::harness::check_by_text;
use rover_test_harness::hooks::{HighlightRequest, RefactoringRequest, expect_hook};
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::util::trim_indent;
use smol_str::SmolStr;

use crate::engine::with_mock_trait_member_chooser;

const CLASS: &str = "ImplementMembersHandlerTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        CLASS,
        "test available via override shortcut",
        test_available_via_override_shortcut,
    );
    runner.register_ported(
        CLASS,
        "test available via quick fix",
        test_available_via_quick_fix,
    );
    runner.register_ported(
        CLASS,
        "test not available outside of impl",
        test_not_available_outside_of_impl,
    );
}

/// `invokeVia(actionInvoker)`: the chooser selects all members.
fn invoke_via(ctx: &MethodContext<'_>, action_invoker: fn(&mut TestFixture)) {
    ctx.run(|fixture| {
        check_by_text(
            fixture,
            &trim_indent(
                "
            trait T { fn f1(); }
            struct S;
            impl T /*caret*/for S {}
        ",
            ),
            &trim_indent(
                "
            trait T { fn f1(); }
            struct S;
            impl T for S {
                fn f1() {
                    todo!()
                }
            }
        ",
            ),
            "main.rs",
            action_invoker,
        );
    });
}

/// `myFixture.performEditorAction("ImplementMethods")` with `withMockTraitMemberChooser({ _, all,
/// _ -> all })`.
fn test_available_via_override_shortcut(ctx: &MethodContext<'_>) {
    invoke_via(ctx, |fixture| {
        let hooks = fixture.hooks().clone();
        let request = RefactoringRequest {
            kind: SmolStr::new("implement_members"),
            options: serde_json::json!({ "chooser": "all" }),
        };
        fixture.with_editor(|db, editor| expect_hook(hooks.refactor(db, editor, &request)));
    });
}

fn trait_implementation_request() -> HighlightRequest {
    HighlightRequest {
        inspections: vec![SmolStr::new("RsTraitImplementationInspection")],
        ..HighlightRequest::default()
    }
}

fn test_available_via_quick_fix(ctx: &MethodContext<'_>) {
    invoke_via(ctx, |fixture| {
        let hooks = fixture.hooks().clone();
        let request = trait_implementation_request();
        expect_hook(with_mock_trait_member_chooser(
            serde_json::json!("all"),
            || {
                let available = fixture.with_editor(|db, editor| {
                    expect_hook(hooks.available_intentions(db, editor, &request))
                });
                let matching = available
                    .iter()
                    .filter(|it| *it == "Implement members")
                    .count();
                assert!(
                    matching == 1,
                    "Expected a single `Implement members` intention, available: {available:?}"
                );
                fixture.with_editor(|db, editor| {
                    expect_hook(hooks.apply_intention(db, editor, &request, "Implement members"))
                });
            },
        ));
    });
}

fn test_not_available_outside_of_impl(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.inline_main(&trim_indent(
            "
            trait T { fn f1(); }
            struct /*caret*/S;
            impl T for S {}
        ",
        ));
        let hooks = fixture.hooks().clone();
        ImplementMembersMarks::NO_IMPL_IN_HANDLER.check_hit(|| {
            let enabled = expect_hook(fixture.with_editor(|db, editor| {
                hooks.is_editor_action_enabled(db, editor, "ImplementMethods")
            }));
            assert!(!enabled);
        });
        let available = expect_hook(hooks.available_intentions(
            fixture.db(),
            fixture.editor(),
            &HighlightRequest::default(),
        ));
        assert!(!available.iter().any(|it| it == "Implement members"));
    });
}
