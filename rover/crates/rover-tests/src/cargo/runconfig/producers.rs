mod bench_run_configuration_producer_test;
mod executable_run_configuration_producer_test;
mod run_configuration_producer_test;
mod test_run_configuration_producer_test;

use rover_test_harness::harness::RunConfigurationProducerTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::runconfig::producers::ProducerFixture;

/// Runs the body of a `RunConfigurationProducerTestBase` test.
fn run(ctx: &MethodContext<'_>, body: impl Fn(&mut ProducerFixture<'_>)) {
    RunConfigurationProducerTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .run_producer_test(&ctx.method.name, body);
}

pub fn register(runner: &mut CorpusRunner) {
    bench_run_configuration_producer_test::register(runner);
    executable_run_configuration_producer_test::register(runner);
    run_configuration_producer_test::register(runner);
    test_run_configuration_producer_test::register(runner);
}
