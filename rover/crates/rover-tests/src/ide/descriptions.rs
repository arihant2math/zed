//! Test methods checking IntelliJ resources and UI that the engine does not have: the
//! description pages of inspections, intentions and postfix templates shown in the IntelliJ
//! settings, and the Swing color settings page.

use rover_test_harness::json_runner::{CorpusRunner, Unsupported};

pub fn register(runner: &mut CorpusRunner) {
    let description_tests = [
        (
            "RsInspectionsTestBase",
            "testInspectionHasDocumentation",
            "inspectionDescriptions",
        ),
        (
            "RsIntentionDocumentationTest",
            "test intentions has documentation",
            "intentionDescriptions",
        ),
        (
            "RsIntentionTestBase",
            "test intention has documentation",
            "intentionDescriptions",
        ),
        (
            "RsPostfixTemplateTest",
            "test template has documentation",
            "postfixTemplates",
        ),
    ];
    for (class, method, resources) in description_tests {
        runner.register_method(class, method, move |_| {
            Err(Unsupported::new(format!(
                "the `{resources}` description resources are not part of the engine"
            )))
        });
    }
    runner.register_dropped(
        "RsColorSettingsPageTest",
        "test color settings demo page",
        "IntelliJ Swing ColorSettingsPage preview panel",
    );
}
