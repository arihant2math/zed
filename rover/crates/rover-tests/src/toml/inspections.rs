//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/inspections/CargoTomlCrateInspectionTestBase.kt

mod cargo_toml_cyclic_feature_inspection_test;
mod missing_features_inspection_test;

use indexmap::IndexMap;
use rover_test_harness::harness::{CargoTomlTestBase, HighlightFlags};
use rover_test_harness::json_runner::{CorpusRunner, DriverContext, Unsupported};
use rover_toml::crates::local::CargoRegistryCrate;

use super::crates::{mocked_crates, with_mocked_crates};

const CLASS: &str = "CargoTomlCrateInspectionTestBase";

/// `runTest(crates)`: the crates local index is enabled and mocked with `crates`
/// (`withMockedCrates`).
fn base(
    ctx: &DriverContext<'_>,
    crates: IndexMap<String, CargoRegistryCrate>,
) -> Result<CargoTomlTestBase, Unsupported> {
    let inspection = ctx
        .file
        .base_class_symbols()
        .first()
        .copied()
        .ok_or_else(|| Unsupported::new("the test class does not name its inspection"))?
        .to_owned();
    Ok(CargoTomlTestBase::with_inspection(&inspection)
        .with_config(with_mocked_crates(ctx.config.clone(), crates))
        .named(&ctx.method.name))
}

/// `doTest(code, crates...)`: `myFixture.checkHighlighting()` of `Cargo.toml`.
fn do_test(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let code = ctx.call.string(0)?;
    let base = base(ctx, mocked_crates(ctx, 1)?)?;
    base.check_by_text(code, HighlightFlags::WARNINGS);
    Ok(())
}

/// `checkFix(fixName, before, after, crates...)`: `checkFixByText` with weak warnings.
fn check_fix(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (fix_name, before, after) = (call.string(0)?, call.string(1)?, call.string(2)?);
    let base = base(ctx, mocked_crates(ctx, 3)?)?;
    base.check_fix_by_text(
        fix_name,
        before,
        after,
        HighlightFlags {
            check_weak_warn: true,
            ..HighlightFlags::default()
        },
    );
    Ok(())
}

pub fn register(runner: &mut CorpusRunner) {
    cargo_toml_cyclic_feature_inspection_test::register(runner);
    missing_features_inspection_test::register(runner);
    runner.register(CLASS, "doTest", do_test);
    runner.register(CLASS, "checkFix", check_fix);
}
