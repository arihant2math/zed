//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/psi/ProcMacroAttributeTest.kt

use rover_base::experiments::RsExperiments;
use rover_test_harness::json_runner::{Arg, CorpusRunner, MethodContext};

const CLASS: &str = "ProcMacroAttributeTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        CLASS,
        "test not a macro if attr macro expansion is disabled 1",
        test_not_a_macro_if_attr_macro_expansion_is_disabled_1,
    );
    runner.register_ported(
        CLASS,
        "test not a macro if attr macro expansion is disabled 2",
        test_not_a_macro_if_attr_macro_expansion_is_disabled_2,
    );
}

/// `setExperimentalFeatureEnabled(ATTR_PROC_MACROS, false, testRootDisposable)`.
fn without_attr_proc_macros<'a>(ctx: &MethodContext<'a>) -> MethodContext<'a> {
    let mut config = ctx.config.clone();
    config
        .experimental_features
        .push((RsExperiments::ATTR_PROC_MACROS.into(), false));
    MethodContext {
        runner: ctx.runner,
        file: ctx.file,
        method: ctx.method,
        config,
    }
}

fn test_not_a_macro_if_attr_macro_expansion_is_disabled_1(ctx: &MethodContext<'_>) {
    without_attr_proc_macros(ctx).call(
        "doTest",
        vec![
            Arg::string(
                "
            use test_proc_macros::attr_as_is;

            #[attr_as_is]
            mod foo {}
        ",
            ),
            Arg::symbol("None"),
        ],
    );
}

fn test_not_a_macro_if_attr_macro_expansion_is_disabled_2(ctx: &MethodContext<'_>) {
    without_attr_proc_macros(ctx).call(
        "doTest",
        vec![
            Arg::string(
                "
            use test_proc_macros::attr_as_is;

            #[attr_as_is]
            #[derive(Foo)]
            struct S;
        ",
            ),
            Arg::symbol("Derive"),
        ],
    );
}
