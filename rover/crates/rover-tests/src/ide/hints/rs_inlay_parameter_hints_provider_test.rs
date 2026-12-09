//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/hints/parameter/RsInlayParameterHintsProviderTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/hints/type/RsInlayTypeHintsProviderTest.kt

use rover_ide::hints::parameter::rs_inlay_parameter_hints::RsInlayParameterHints;
use rover_syntax::generated::nodes::RsMethodCall;
use rover_test_harness::file_tree::file_tree_from_text;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};

use crate::psi_util::find_element_in_editor;

pub fn register(runner: &mut CorpusRunner) {
    for class in [
        "RsInlayParameterHintsProviderTest",
        "RsInlayTypeHintsProviderTest",
    ] {
        runner.register_ported(class, "test don't touch ast", test_don_t_touch_ast);
    }
}

fn test_don_t_touch_ast(ctx: &MethodContext<'_>) {
    ctx.run(|fixture| {
        fixture.create_and_open_file_with_caret_marker(&file_tree_from_text(
            "
        //- main.rs
            mod foo;
            use foo::Foo;

            fn main() {
                Foo.bar(92)
            }     //^
        //- foo.rs
            struct Foo;
            impl Foo { fn bar(&self, x: i32) {} }
        ",
        ));
        let target = find_element_in_editor::<RsMethodCall>(fixture);
        fixture.check_ast_not_loaded(|_| true);
        let inlays = RsInlayParameterHints::provide_hints(
            fixture.db(),
            &target.upcast(),
            RsInlayParameterHints::SMART_OPTION.default_value,
        );
        assert!(inlays.len() == 1);
    });
}
