//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/resolve/CargoTomlKeyResolveTest.kt

use rover_test_harness::file_tree::file_tree;
use rover_test_harness::harness::RsResolveTestBase;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

/// `checkResolve(code)`: `doResolveTest<TomlKeySegment>` of `Cargo.toml` with `code` next to a
/// `dep-lib` directory with an empty `lib.rs`.
fn check_resolve(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let tree = file_tree(|it| {
        it.toml("Cargo.toml", code);
        it.dir("dep-lib", |it| {
            it.rust("lib.rs", "");
        });
    });
    RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .stub_only_resolve_tree(&tree);
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register("CargoTomlKeyResolveTest", "checkResolve", check_resolve);
}
