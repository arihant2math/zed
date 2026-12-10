//! Hand ports of the TOML tests that are not fully literal.

mod cargo_toml_find_usages_test;
mod cargo_toml_goto_super_handler_test;
mod cargo_toml_psi_pattern_test;
mod cargo_toml_rename_test;
mod completion;
pub(crate) mod crates;
mod inspections;
mod resolve;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    cargo_toml_find_usages_test::register(runner);
    cargo_toml_goto_super_handler_test::register(runner);
    cargo_toml_psi_pattern_test::register(runner);
    cargo_toml_rename_test::register(runner);
    completion::register(runner);
    crates::register(runner);
    inspections::register(runner);
    resolve::register(runner);
}
