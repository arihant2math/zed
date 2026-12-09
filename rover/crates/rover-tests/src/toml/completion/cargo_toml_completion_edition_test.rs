//! Ported from intellij-rust: src/test/kotlin/org/rust/toml/completion/CargoTomlCompletionEditionTest.kt

use rover_test_harness::harness::CargoTomlTestBase;
use rover_test_harness::json_runner::{CorpusRunner, MethodContext};
use rover_test_harness::register_ported;

/// The parameters of the test class: the section the `edition` key is in.
const SECTION_NAMES: [&str; 6] = [
    "[package]",
    "[lib]",
    "[[bench]]",
    "[[test]]",
    "[[bin]]",
    "[[example]]",
];

fn base(ctx: &MethodContext<'_>) -> CargoTomlTestBase {
    CargoTomlTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
}

fn do_single_completion(ctx: &MethodContext<'_>, before: &str, after: &str) {
    for section_name in SECTION_NAMES {
        base(ctx).do_single_completion(
            &before.replace("$sectionName", section_name),
            &after.replace("$sectionName", section_name),
        );
    }
}

fn check_no_completion(ctx: &MethodContext<'_>, code: &str) {
    for section_name in SECTION_NAMES {
        base(ctx).check_no_completion(&code.replace("$sectionName", section_name));
    }
}

fn key_completion(ctx: &MethodContext<'_>) {
    do_single_completion(
        ctx,
        "
        $sectionName
        edi<caret>
    ",
        "
        $sectionName
        edition<caret>
    ",
    );
}

fn value_2018_completion_without_quotes(ctx: &MethodContext<'_>) {
    do_single_completion(
        ctx,
        "
        $sectionName
        edition = 8<caret>
    ",
        "
        $sectionName
        edition = \"2018<caret>\"
    ",
    );
}

fn value_2018_completion_with_quotes(ctx: &MethodContext<'_>) {
    do_single_completion(
        ctx,
        "
        $sectionName
        edition = \"8<caret>\"
    ",
        "
        $sectionName
        edition = \"2018<caret>\"
    ",
    );
}

fn value_2015_completion_without_quotes(ctx: &MethodContext<'_>) {
    do_single_completion(
        ctx,
        "
        $sectionName
        edition = 5<caret>
    ",
        "
        $sectionName
        edition = \"2015<caret>\"
    ",
    );
}

fn value_2015_completion_with_quotes(ctx: &MethodContext<'_>) {
    do_single_completion(
        ctx,
        "
        $sectionName
        edition = \"5<caret>\"
    ",
        "
        $sectionName
        edition = \"2015<caret>\"
    ",
    );
}

fn other_values_are_not_completed(ctx: &MethodContext<'_>) {
    check_no_completion(
        ctx,
        "
        $sectionName
        edition = \"3<caret>\"
    ",
    );
}

fn values_for_different_keys_are_not_completed(ctx: &MethodContext<'_>) {
    check_no_completion(
        ctx,
        "
        $sectionName
        edidition = \"8<caret>\"
    ",
    );
}

pub fn register(runner: &mut CorpusRunner) {
    register_ported!(
        runner,
        "CargoTomlCompletionEditionTest",
        [
            key_completion,
            value_2018_completion_without_quotes,
            value_2018_completion_with_quotes,
            value_2015_completion_without_quotes,
            value_2015_completion_with_quotes,
            other_values_are_not_completed,
            values_for_different_keys_are_not_completed
        ]
    );
}
