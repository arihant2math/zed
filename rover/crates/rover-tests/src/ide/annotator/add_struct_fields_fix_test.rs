//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/annotator/fixes/AddStructFieldsFixTest.kt

use rover_test_harness::json_runner::{Arg, Call, CorpusRunner, DriverContext, Unsupported};

const CLASS: &str = "AddStructFieldsFixTest";
const ADD_MISSING_FIELDS: &str = "Add missing fields";
const RECURSIVELY_ADD_MISSING_FIELDS: &str = "Recursively add missing fields";

/// Runs `checkFixByText(fixName, before, after)` of the annotation test base.
fn check_fix_by_text(
    ctx: &DriverContext<'_>,
    fix_name: &str,
    before: &str,
    after: &str,
) -> Result<(), Unsupported> {
    let call = Call {
        callee: "checkFixByText".to_owned(),
        args: vec![
            Arg::string(fix_name),
            Arg::string(before),
            Arg::string(after),
        ],
        defined_in: None,
        type_args: Vec::new(),
    };
    let driver = ctx
        .runner
        .find_driver(ctx.file, &call, true)
        .ok_or_else(|| Unsupported::new(format!("no driver for `{CLASS}.checkFixByText`")))?;
    driver(&DriverContext {
        runner: ctx.runner,
        file: ctx.file,
        method: ctx.method,
        call: &call,
        config: ctx.config.clone(),
    })
}

/// `checkBothQuickFix(before, after)`: both the plain and the recursive fix give `after`.
fn check_both_quick_fix(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (before, after) = (ctx.call.string(0)?, ctx.call.string(1)?);
    check_fix_by_text(ctx, ADD_MISSING_FIELDS, before, after)?;
    check_fix_by_text(ctx, RECURSIVELY_ADD_MISSING_FIELDS, before, after)
}

/// `checkRecursiveQuickFix(before, after)`: the recursive fix gives `after`.
fn check_recursive_quick_fix(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (before, after) = (ctx.call.string(0)?, ctx.call.string(1)?);
    check_fix_by_text(ctx, RECURSIVELY_ADD_MISSING_FIELDS, before, after)
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkBothQuickFix", check_both_quick_fix);
    runner.register(CLASS, "checkRecursiveQuickFix", check_recursive_quick_fix);
}
