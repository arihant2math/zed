//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/resolve/CargoTomlUrlResolveTest.kt

use rover_test_harness::hooks::{ResolveOutcome, expect_hook};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_test_harness::util::trim_indent;

const CLASS: &str = "CargoTomlUrlResolveTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "checkUrlReference", check_url_reference);
    runner.register(CLASS, "checkNoUrlReference", check_no_url_reference);
}

/// `checkUrlReference(code, url)`: the reference at the caret of `Cargo.toml` is a web
/// reference to `url`.
fn check_url_reference(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = trim_indent(ctx.call.string(0)?);
    let url = ctx.call.string(1)?.to_owned();
    ctx.base().run(|fixture| {
        fixture.inline_file(&code, "Cargo.toml");
        let actual = expect_hook(fixture.hooks().web_reference_url_at(
            fixture.db(),
            fixture.file_id(),
            fixture.caret_offset(),
        ));
        assert_eq!(
            Some(&url),
            actual.as_ref(),
            "expected a web reference at the caret"
        );
    });
    Ok(())
}

/// `checkNoUrlReference(code)`: there is no reference at the caret of `Cargo.toml`.
fn check_no_url_reference(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = trim_indent(ctx.call.string(0)?);
    ctx.base().run(|fixture| {
        fixture.inline_file(&code, "Cargo.toml");
        let (db, file, offset) = (fixture.db(), fixture.file_id(), fixture.caret_offset());
        let web_url = expect_hook(fixture.hooks().web_reference_url_at(db, file, offset));
        assert_eq!(None, web_url, "unexpected web reference at the caret");
        let outcome = expect_hook(fixture.hooks().resolve_at(db, file, offset, false));
        assert!(
            matches!(outcome, ResolveOutcome::NoReference),
            "unexpected reference at the caret: {outcome:?}"
        );
    });
    Ok(())
}
