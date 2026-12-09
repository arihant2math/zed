//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/resolve/CargoTomlFeatureDependencyReferenceProviderTest.kt

use rover_test_harness::harness::RsResolveTestBase;
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

/// `checkResolve(code)`: `checkByCodeToml<TomlLiteral, TomlKeySegment>(code)`.
fn check_resolve(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsResolveTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check_by_code_in(ctx.call.string(0)?, "Cargo.toml");
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register(
        "CargoTomlFeatureDependencyReferenceProviderTest",
        "checkResolve",
        check_resolve,
    );
}
