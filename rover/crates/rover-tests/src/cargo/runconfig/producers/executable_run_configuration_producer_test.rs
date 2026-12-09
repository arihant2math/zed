//! Ported from intellij-rust: src/test/kotlin/org/rust/cargo/runconfig/producers/ExecutableRunConfigurationProducerTest.kt

use rover_test_harness::hooks::RunConfigurationProducerKind;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::runconfig::producers::ProducerElement;
use serde_json::json;

use super::run;

fn test_executable_producer_works_for_bin(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin("hello", "src/main.rs", None).open();
        });
        f.check_on_top_level("RsFile");
    });
}

fn test_executable_producer_works_for_example(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.example("hello", "example/hello.rs", None).open();
        });
        f.check_on_leaf();
    });
}

fn test_executable_producer_disabled_for_lib(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.lib("hello", "src/lib.rs", None).open();
        });
        f.check_on_leaf();
    });
}

fn test_executable_producer_remembers_context(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin("foo", "bin/foo.rs", None);
            b.bin("bar", "bin/bar.rs", None);
        });
        f.fixture.open_file_in_editor("bin/foo.rs");
        let ctx1 = ProducerElement::File(f.fixture.file_id());
        f.fixture.open_file_in_editor("bin/bar.rs");
        let ctx2 = ProducerElement::File(f.fixture.file_id());
        f.do_test_remembers_context(RunConfigurationProducerKind::Executable, ctx1, ctx2);
    });
}

fn test_executable_configuration_uses_default_environment(ctx: &MethodContext<'_>) {
    run(ctx, |f| {
        f.test_project(|b| {
            b.bin("hello", "src/main.rs", None).open();
        });
        f.modify_template_configuration(json!({
            "channel": "NIGHTLY",
            "requiredFeatures": false,
            "allFeatures": true,
            "emulateTerminal": true,
            "withSudo": true,
            "buildTarget": "LOCAL",
            "isRedirectInput": true,
            "backtrace": "FULL",
            "env": { "envs": { "FOO": "BAR" }, "passParentEnvs": true },
        }));
        f.check_on_top_level("RsFile");
    });
}

pub fn register(runner: &mut CorpusRunner) {
    runner.register_ported(
        "ExecutableRunConfigurationProducerTest",
        "test executable producer works for bin",
        test_executable_producer_works_for_bin,
    );
    runner.register_ported(
        "ExecutableRunConfigurationProducerTest",
        "test executable producer works for example",
        test_executable_producer_works_for_example,
    );
    runner.register_ported(
        "ExecutableRunConfigurationProducerTest",
        "test executable producer disabled for lib",
        test_executable_producer_disabled_for_lib,
    );
    runner.register_ported(
        "ExecutableRunConfigurationProducerTest",
        "test executable producer remembers context",
        test_executable_producer_remembers_context,
    );
    runner.register_ported(
        "ExecutableRunConfigurationProducerTest",
        "test executable configuration uses default environment",
        test_executable_configuration_uses_default_environment,
    );
}
