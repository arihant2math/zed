mod cargo_toml_completion_contributor_test;
mod cargo_toml_completion_edition_test;
mod cargo_toml_completion_test_base;
mod cargo_toml_dependencies_completion_test;
mod cargo_toml_dependency_features_completion_provider_test;
mod cargo_toml_dependency_keys_completion_provider_test;
mod cargo_toml_feature_dependency_completion_provider_test;
mod cargo_toml_path_completion_test;
mod local_cargo_toml_completion_test_base;
mod rs_cfg_feature_completion_provider_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    cargo_toml_completion_contributor_test::register(runner);
    cargo_toml_completion_edition_test::register(runner);
    cargo_toml_completion_test_base::register(runner);
    cargo_toml_dependencies_completion_test::register(runner);
    cargo_toml_dependency_features_completion_provider_test::register(runner);
    cargo_toml_dependency_keys_completion_provider_test::register(runner);
    cargo_toml_feature_dependency_completion_provider_test::register(runner);
    cargo_toml_path_completion_test::register(runner);
    local_cargo_toml_completion_test_base::register(runner);
    rs_cfg_feature_completion_provider_test::register(runner);
}
