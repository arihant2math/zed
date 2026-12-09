mod cargo_features_modification_test;
mod cargo_packages_test;
mod cargo_project_deduplication_test;
mod cargo_projects_service_test;
mod cargo_stdlib_packages_test;
mod cargo_toml_watcher_integration_test;
mod cargo_toml_watcher_test;

pub(crate) use cargo_packages_test::CUSTOM_TARGET_JSON;
use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    cargo_features_modification_test::register(runner);
    cargo_packages_test::register(runner);
    cargo_project_deduplication_test::register(runner);
    cargo_projects_service_test::register(runner);
    cargo_stdlib_packages_test::register(runner);
    cargo_toml_watcher_integration_test::register(runner);
    cargo_toml_watcher_test::register(runner);
}
