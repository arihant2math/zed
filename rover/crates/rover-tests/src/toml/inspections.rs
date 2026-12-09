//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/inspections/CargoTomlCrateInspectionTestBase.kt

mod missing_features_inspection_test;

use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::experiments::RsExperiments;
use rover_test_harness::harness::{CargoTomlTestBase, HighlightFlags};
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use rover_toml::crates::local::{
    CargoRegistryCrate, CargoRegistryCrateVersion, CratesLocalIndexService,
    TestCratesLocalIndexServiceImpl,
};

const CLASS: &str = "CargoTomlCrateInspectionTestBase";

/// `CargoRegistryCrateVersion(version, isYanked, features)`.
fn registry_crate_version(arg: &Arg) -> Option<CargoRegistryCrateVersion> {
    let Arg::Call { callee, args } = arg else {
        return None;
    };
    match (callee.as_str(), args.as_slice()) {
        ("CargoRegistryCrateVersion", [version, is_yanked, features]) => {
            Some(CargoRegistryCrateVersion {
                version: version.as_str()?.to_owned(),
                is_yanked: is_yanked.as_bool()?,
                features: match features {
                    Arg::Call { callee, args } if callee == "emptyList" && args.is_empty() => {
                        Vec::new()
                    }
                    _ => features
                        .as_strings()?
                        .into_iter()
                        .map(str::to_owned)
                        .collect(),
                },
            })
        }
        _ => None,
    }
}

/// `CargoRegistryCrate.of(versions...)` or `CargoRegistryCrate(listOf(versions...))`.
fn registry_crate(arg: &Arg) -> Option<CargoRegistryCrate> {
    let Arg::Call { callee, args } = arg else {
        return None;
    };
    match (callee.as_str(), args.as_slice()) {
        ("CargoRegistryCrate.of", versions) => {
            let versions = versions
                .iter()
                .map(Arg::as_str)
                .collect::<Option<Vec<_>>>()?;
            Some(CargoRegistryCrate::of(&versions))
        }
        ("CargoRegistryCrate", [Arg::Call { callee, args }]) if callee == "listOf" => {
            Some(CargoRegistryCrate {
                versions: args
                    .iter()
                    .map(registry_crate_version)
                    .collect::<Option<_>>()?,
            })
        }
        _ => None,
    }
}

/// The `vararg crates: Pair<String, CargoRegistryCrate>` following the `strings` leading
/// string arguments.
fn mocked_crates(
    ctx: &DriverContext<'_>,
    strings: usize,
) -> Result<IndexMap<String, CargoRegistryCrate>, Unsupported> {
    let mut crates = IndexMap::new();
    for arg in ctx.call.positional().into_iter().skip(strings) {
        let parsed = match arg {
            Arg::Pair { first, second } => first.as_str().zip(registry_crate(second)),
            _ => None,
        };
        let Some((name, crate_)) = parsed else {
            return Err(Unsupported::new(format!(
                "`{}` with an unsupported crate {arg:?}",
                ctx.call.callee
            )));
        };
        crates.insert(name.to_owned(), crate_);
    }
    Ok(crates)
}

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
    let mut config = ctx.config.clone();
    config
        .experimental_features
        .push((RsExperiments::CRATES_LOCAL_INDEX.into(), true));
    config.set_up.push(Arc::new(move |fixture| {
        let index = TestCratesLocalIndexServiceImpl::new();
        index.set_test_crates(crates.clone());
        fixture
            .db()
            .register_service::<dyn CratesLocalIndexService>(Arc::new(index));
    }));
    Ok(CargoTomlTestBase::with_inspection(&inspection)
        .with_config(config)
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
    missing_features_inspection_test::register(runner);
    runner.register(CLASS, "doTest", do_test);
    runner.register(CLASS, "checkFix", check_fix);
}
