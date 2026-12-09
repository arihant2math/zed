//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/resolve/RsClosuresResolveTest.kt

use rover_test_harness::harness::RsResolveTestBase;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

const FN_LANG_ITEMS: &str = r#"
            #[lang = "fn_once"]
            trait FnOnce<Args> { type Output; }

            #[lang = "fn_mut"]
            trait FnMut<Args>: FnOnce<Args> { }

            #[lang = "fn"]
            trait Fn<Args>: FnMut<Args> { }
        "#;

/// `checkByCode(code)`, with the `Fn*` lang items in front of the code.
fn check_by_code(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = format!("{FN_LANG_ITEMS}\n\n{}", ctx.call.string(0)?);
    RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check_by_code(&code);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("RsClosuresResolveTest", "checkByCode", check_by_code);
}
