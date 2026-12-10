//! The run configuration tests of the toolchain test suite: running and building Cargo
//! projects, and the test tree of `cargo test` runs.

mod cargo_build_manager_test;
mod cargo_test_node_info_test;
mod cargo_test_runner_test;
mod run_configuration_test;

use rover_test_harness::json_runner::CorpusRunner;
use rover_test_harness::runconfig::build::CargoBuildFixture;
use rover_test_harness::toolchain::{RsWithToolchainTestBase, ToolchainFixture};

/// Hand-ported test methods by their Kotlin names.
pub(crate) type Tests<'a, F> = &'a [(&'a str, fn(&mut F))];

/// Registers the hand-ported run configuration tests.
pub fn register(runner: &mut CorpusRunner) {
    runner.support_deferred("src/test/kotlin/org/rustSlowTests/cargo/runconfig/");
    run_configuration_test::register(runner);
    cargo_test_runner_test::register(runner);
    cargo_test_node_info_test::register(runner);
    cargo_build_manager_test::register(runner);
}

/// Registers test methods of `class` running on a [`ToolchainFixture`].
pub(crate) fn register_toolchain_tests(
    runner: &mut CorpusRunner,
    class: &str,
    tests: Tests<'_, ToolchainFixture>,
) {
    for &(method, body) in tests {
        runner.register_method(class, method, move |ctx| {
            RsWithToolchainTestBase::new(ctx.base()).run(body);
            Ok(())
        });
    }
}

/// Registers test methods of `class` running on a [`CargoBuildFixture`].
pub(crate) fn register_build_tests(
    runner: &mut CorpusRunner,
    class: &str,
    tests: Tests<'_, CargoBuildFixture>,
) {
    for &(method, body) in tests {
        runner.register_method(class, method, move |ctx| {
            CargoBuildFixture::run(&RsWithToolchainTestBase::new(ctx.base()), body);
            Ok(())
        });
    }
}
