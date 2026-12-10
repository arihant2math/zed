//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/intentions/RsIntentionDocumentationTest.kt
//!
//! Test methods checking the description pages of inspections, intentions and postfix
//! templates shown in the IntelliJ settings, and the Swing color settings page.

use rover_ide::framework::action::{IntentionAction, short_type_name};
use rover_ide::intentions::{
    ConvertToStructIntention, ConvertToTupleIntention, ExtractEnumVariantIntention,
    ExtractStructFieldsIntention, RsRefactoringAdaptorIntention,
};
use rover_test_harness::fixture::{check_html_style, html_style, resource_as_string};
use rover_test_harness::json_runner::{
    Arg, CorpusRunner, Unsupported, corpus_subclasses, corpus_subclasses_with_base_args,
};

use crate::engine::highlight::{all_intentions, intention_by_class};

pub fn register(runner: &mut CorpusRunner) {
    runner.register_method(
        "RsInspectionsTestBase",
        "testInspectionHasDocumentation",
        |_| {
            Err(Unsupported::new(
                "the `inspectionDescriptions` description resources are not part of the engine",
            ))
        },
    );
    runner.register_method(
        "RsPostfixTemplateTest",
        "test template has documentation",
        |_| {
            postfix_template_test_classes_have_documentation();
            Ok(())
        },
    );
    runner.register_method(
        "RsIntentionDocumentationTest",
        "test intentions has documentation",
        |_| {
            intentions_have_documentation();
            Ok(())
        },
    );
    runner.register_method(
        "RsIntentionTestBase",
        "test intention has documentation",
        |_| {
            intention_test_classes_have_documentation();
            Ok(())
        },
    );
    runner.register_dropped(
        "RsColorSettingsPageTest",
        "test color settings demo page",
        "IntelliJ Swing ColorSettingsPage preview panel",
    );
}

/// `RsIntentionDocumentationTest`: every registered intention, all of which are in a `Rust`
/// category, has a description page and before and after templates.
fn intentions_have_documentation() {
    let files = [
        "before.rs.template",
        "after.rs.template",
        "description.html",
    ];
    for intention in all_intentions() {
        let class = intention.class_name();
        let directory = format!("intentionDescriptions/{class}");
        for file in files {
            let Some(text) = resource_as_string(&format!("{directory}/{file}")) else {
                panic!(
                    "No inspection description for {class}.\nAdd {} to src/main/resources/{directory}",
                    files.join(", ")
                );
            };
            if file.ends_with(".html") {
                check_html_style(&text);
            }
        }
    }
}

/// `RsIntentionTestBase.test intention has documentation`, run for the intention of every test
/// class extending `RsIntentionTestBase`, as JUnit runs it once per such class.
fn intention_test_classes_have_documentation() {
    let failures: Vec<String> = corpus_subclasses("RsIntentionTestBase")
        .iter()
        .filter_map(|test| {
            let class = *test.base_class_symbols().first()?;
            let intention = intention_by_class(class).ok()?;
            is_element_base_intention(intention).then_some(class)
        })
        .filter_map(|class| intention_documentation_failure(class).err())
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn intention_documentation_failure(class: &str) -> Result<(), String> {
    let directory = format!("intentionDescriptions/{class}");
    let check_file_exists = |file: &str| {
        let path = format!("{directory}/{file}");
        resource_as_string(&path).ok_or_else(|| format!("No {file} found for {class} ({path})"))
    };
    let description = check_file_exists("description.html")?;
    html_style(&description).map_err(|message| format!("{class}: {message}"))?;
    check_file_exists("before.rs.template")?;
    check_file_exists("after.rs.template")?;
    Ok(())
}

/// `RsPostfixTemplateTest.test template has documentation`, run for the template of every test
/// class extending `RsPostfixTemplateTest`, as JUnit runs it once per such class.
fn postfix_template_test_classes_have_documentation() {
    let tests = corpus_subclasses_with_base_args("RsPostfixTemplateTest");
    assert!(
        !tests.is_empty(),
        "no subclasses of `RsPostfixTemplateTest`"
    );
    let failures: Vec<String> = tests
        .iter()
        .map(|(test, args)| {
            let class = args.first().and_then(Arg::symbol_name).unwrap_or_else(|| {
                panic!(
                    "`{}` does not pass a postfix template class to `RsPostfixTemplateTest`",
                    test.class
                )
            });
            postfix_template_documentation_failure(class)
        })
        .filter_map(Result::err)
        .collect();
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn postfix_template_documentation_failure(class: &str) -> Result<(), String> {
    let directory = format!("postfixTemplates/{class}");
    let description = format!("{directory}/description.html");
    let text = resource_as_string(&description)
        .ok_or_else(|| format!("No postfix template description for {class} ({description})"))?;
    html_style(&text).map_err(|message| format!("{class}: {message}"))?;
    for file in ["before.rs.template", "after.rs.template"] {
        let path = format!("{directory}/{file}");
        let text = resource_as_string(&path).ok_or_else(|| format!("No `{file}` for {class}"))?;
        if text.trim().is_empty() {
            return Err(format!("Please add example text into `{path}`"));
        }
    }
    Ok(())
}

/// Whether `intention` is an `RsElementBaseIntentionAction`. The engine intentions that are not
/// are the refactoring adaptors; intentions unknown to the engine, like IntelliJ's own, never are.
fn is_element_base_intention(intention: &dyn IntentionAction) -> bool {
    fn class_name<T: RsRefactoringAdaptorIntention + IntentionAction>() -> &'static str {
        short_type_name(std::any::type_name::<T>())
    }
    let refactoring_adaptors = [
        class_name::<ConvertToStructIntention>(),
        class_name::<ConvertToTupleIntention>(),
        class_name::<ExtractEnumVariantIntention>(),
        class_name::<ExtractStructFieldsIntention>(),
    ];
    !refactoring_adaptors.contains(&intention.class_name())
}
