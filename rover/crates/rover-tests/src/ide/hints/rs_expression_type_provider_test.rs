//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/hints/type/RsExpressionTypeProviderTest.kt

use rover_base::openapiext::utils::UtilsStringExt;
use rover_ide::framework::action::find_element_at;
use rover_ide::hints::type_::rs_expression_type_provider::RsExpressionTypeProvider;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

use crate::engine::resolve::rust_root;

fn do_test(ctx: &DriverContext<'_>, code: &str, type_: &str) {
    ctx.base().run(|fixture| {
        fixture.inline_main(code);
        let db = fixture.db();
        let root = rust_root(db, fixture.file_id()).expect("the opened file is a Rust file");
        let element =
            find_element_at(&root, fixture.caret_offset()).expect("No element under the caret");

        let provider = RsExpressionTypeProvider;
        let expressions = provider.get_expressions_at(db, &element);
        let actual = expressions
            .iter()
            .map(|it| provider.get_information_hint(db, it))
            .collect::<Vec<_>>()
            .join(", ");
        assert_eq!(type_.escaped(), actual);
    });
}

fn do_test_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    do_test(ctx, ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsExpressionTypeProviderTest", "doTest", do_test_driver);
}
