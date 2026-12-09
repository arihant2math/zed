mod cargo_toml_resolve_test_base;
mod rs_cfg_feature_reference_provider_test;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    cargo_toml_resolve_test_base::register(runner);
    rs_cfg_feature_reference_provider_test::register(runner);
}
