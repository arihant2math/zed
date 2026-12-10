//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/crates/local/CratesLocalIndexServiceTest.kt

use std::collections::BTreeSet;
use std::sync::{Arc, Mutex, OnceLock};

use rover_base::cancel::CancellationSource;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_toml::crates::local::crates_local_index_service::CratesLocalIndexService;
use rover_toml::crates::local::crates_local_index_service_impl::CratesLocalIndexServiceImpl;
use rover_toml::crates::local::crates_local_index_updater::CratesLocalIndexUpdater;

const CLASS: &str = "CratesLocalIndexServiceTest";

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        CLASS,
        "test index has many crates",
        test_index_has_many_crates,
    );
    runner.register_ported(CLASS, "test index has tokio", test_index_has_tokio);
    runner.register_ported(
        CLASS,
        "test tokio first published version",
        test_tokio_first_published_version,
    );
    runner.register_ported(
        CLASS,
        "test tokio version is yanked",
        test_tokio_version_is_yanked,
    );
    runner.register_ported(CLASS, "test tokio features", test_tokio_features);
    runner.register_ported(
        CLASS,
        "test code-generation-example has specific versions",
        test_code_generation_example_has_specific_versions,
    );
}

/// Whether `updateCratesIoIndexIfNeeded` already updated the index in this process.
static IS_CRATES_IO_INDEX_UPDATED: Mutex<bool> = Mutex::new(false);

/// `cratesService`, created by the first test of the process and shared by the others.
static CRATES_SERVICE: OnceLock<Arc<CratesLocalIndexServiceImpl>> = OnceLock::new();

/// `setUp` with `updateCratesIoIndexIfNeeded`, then `body` with the `cratesService`.
fn run(ctx: &MethodContext<'_>, body: impl Fn(&dyn CratesLocalIndexService)) {
    ctx.run(|fixture| {
        {
            let mut updated = IS_CRATES_IO_INDEX_UPDATED
                .lock()
                .unwrap_or_else(|it| it.into_inner());
            if !*updated {
                let disposable = CancellationSource::new();
                CratesLocalIndexUpdater::update_crates_io_git_index_with_disposable(
                    &disposable.token(),
                );
                *updated = true;
            }
        }
        let service = CRATES_SERVICE.get_or_init(|| {
            let service = CratesLocalIndexServiceImpl::new(fixture.db());
            service.recover_if_needed();
            service.await_loaded_and_updated();
            service
        });
        body(&**service);
    });
}

fn test_index_has_many_crates(ctx: &MethodContext<'_>) {
    run(ctx, |service| {
        let names = service
            .get_all_crate_names()
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert!(names.len() > 50_000);
    });
}

fn test_index_has_tokio(ctx: &MethodContext<'_>) {
    run(ctx, |service| {
        assert!(service.get_crate("tokio").is_ok());
    });
}

fn test_tokio_first_published_version(ctx: &MethodContext<'_>) {
    run(ctx, |service| {
        let tokio = service
            .get_crate("tokio")
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert_eq!(
            tokio.and_then(|it| it.versions.first().map(|it| it.version.clone())),
            Some("0.0.0".to_owned())
        );
    });
}

fn test_tokio_version_is_yanked(ctx: &MethodContext<'_>) {
    run(ctx, |service| {
        let tokio = service
            .get_crate("tokio")
            .unwrap_or_else(|error| panic!("{error:?}"));
        assert!(
            tokio
                .and_then(|it| it.versions.into_iter().find(|it| it.version == "1.0.0"))
                .is_some_and(|it| it.is_yanked)
        );
    });
}

fn test_tokio_features(ctx: &MethodContext<'_>) {
    run(ctx, |service| {
        let tokio = service
            .get_crate("tokio")
            .unwrap_or_else(|error| panic!("{error:?}"));
        let features: Option<BTreeSet<String>> = tokio
            .and_then(|it| it.versions.into_iter().find(|it| it.version == "1.0.0"))
            .map(|it| it.features.into_iter().collect());
        let expected = [
            "io-util",
            "process",
            "macros",
            "rt",
            "io-std",
            "sync",
            "fs",
            "rt-multi-thread",
            "default",
            "test-util",
            "time",
            "net",
            "signal",
            "full",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(features, Some(expected));
    });
}

fn test_code_generation_example_has_specific_versions(ctx: &MethodContext<'_>) {
    run(ctx, |service| {
        let versions: Option<Vec<String>> = service
            .get_crate("code-generation-example")
            .unwrap_or_else(|error| panic!("{error:?}"))
            .map(|it| it.versions.into_iter().map(|it| it.version).collect());
        let versions = versions.expect("no versions");
        assert!(versions.iter().any(|it| it == "0.1.0"));
        assert!(versions.iter().any(|it| it == "0.2.0"));
    });
}
