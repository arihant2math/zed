//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/formatter/RsTrailingCommaFormatProcessorTest.kt

use rover_cargo::project::settings::RustfmtProjectSettingsService;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsStructItem;
use rover_test_harness::hooks::expect_hook;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "RsTrailingCommaFormatProcessorTest",
        "test trailing comma processor works when RustfmtExternalFormatProcessor is used",
        test_trailing_comma_processor_works_when_rustfmt_external_format_processor_is_used,
    );
}

fn test_trailing_comma_processor_works_when_rustfmt_external_format_processor_is_used(
    ctx: &MethodContext<'_>,
) {
    let before = "mod foo {
    struct T1(
        i32,
        i32
                                                            // gap
    );

    struct T2(
        i32,
        i32
    );
}";
    let after = "mod foo {
    struct T1(
        i32,
        i32,
        // gap
    );

    struct T2(
        i32,
        i32
    );
}";
    ctx.run(|fixture| {
        // This enables usage of `RustfmtExternalFormatProcessor`, but not `Rustfmt` itself
        let settings = fixture.db().service::<RustfmtProjectSettingsService>();
        let mut state = settings.state();
        state.use_rustfmt = true;
        settings.load_state(state);
        // `Rustfmt` will not be used because of range restriction
        let text_range = RsPsiFactory::new()
            .create_file(before)
            .syntax_node(fixture.db())
            .syntax()
            .descendants()
            .find_map(RsStructItem::cast)
            .expect("a struct")
            .syntax()
            .text_range();

        fixture.inline_main(before);
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| expect_hook(hooks.reformat(db, editor, Some(text_range))));
        fixture.check_result(after);
    });
}
