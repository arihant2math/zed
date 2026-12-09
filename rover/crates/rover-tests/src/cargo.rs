//! Hand ports of the Cargo tests that are not fully literal.

mod ansi;
mod commands;
mod project;
mod runconfig;
mod toolchain;
mod util;

use rover_test_harness::json_runner::CorpusRunner;

pub fn register(runner: &mut CorpusRunner) {
    ansi::register(runner);
    commands::register(runner);
    project::register(runner);
    runconfig::register(runner);
    toolchain::register(runner);
    util::register(runner);
}
