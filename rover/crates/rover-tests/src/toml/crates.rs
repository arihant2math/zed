mod crates_local_index_service_test;

use std::sync::Arc;

use indexmap::IndexMap;
use rover_base::experiments::RsExperiments;
use rover_test_harness::fixture::TestConfig;
use rover_test_harness::json_runner::{Arg, CorpusRunner, DriverContext, Unsupported};
use rover_toml::crates::local::{
    CargoRegistryCrate, CargoRegistryCrateVersion, CratesLocalIndexService,
    TestCratesLocalIndexServiceImpl,
};

pub fn register(runner: &mut CorpusRunner) {
    crates_local_index_service_test::register(runner);
}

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

/// The `vararg crates: Pair<String, CargoRegistryCrate>` following the first `skip`
/// positional arguments of the call.
pub(crate) fn mocked_crates(
    ctx: &DriverContext<'_>,
    skip: usize,
) -> Result<IndexMap<String, CargoRegistryCrate>, Unsupported> {
    let mut crates = IndexMap::new();
    for arg in ctx.call.positional().into_iter().skip(skip) {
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

/// `runWithEnabledFeatures(CRATES_LOCAL_INDEX) { withMockedCrates(crates) { ... } }`: `config`
/// with the crates local index enabled and answering with `crates`.
pub(crate) fn with_mocked_crates(
    mut config: TestConfig,
    crates: IndexMap<String, CargoRegistryCrate>,
) -> TestConfig {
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
    config
}
