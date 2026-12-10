//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/inspections/CargoTomlCyclicFeatureInspectionTest.kt

use rover_test_harness::harness::{CargoTomlTestBase, HighlightFlags};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};

const CLASS: &str = "CargoTomlCyclicFeatureInspectionTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register(CLASS, "doTest", do_test);
}

/// `doTest(code)`: `myFixture.checkHighlighting()` of `Cargo.toml` with `code`.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    CargoTomlTestBase::with_inspection("CargoTomlCyclicFeatureInspection")
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check_by_text(ctx.call.string(0)?, HighlightFlags::WARNINGS);
    Ok(())
}
