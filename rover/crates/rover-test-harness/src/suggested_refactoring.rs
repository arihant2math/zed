//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/refactoring/suggested/RsSuggestedRefactoringTest.kt

use std::fmt::Write;

use rover_base::text::TextSize;
use rover_ide::framework::suggested_refactoring::{Effect, ErrorLevel, TextFragment};

use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::expect_hook;
use crate::json_runner::{Arg, Call, DriverContext, Unsupported};
use crate::kotlin_dsl::{KtCall, KtChain, KtValue, parse_lambda};
use crate::markers::{
    HighlightCheck, STANDARD_HIGHLIGHT_TAGS, parse_highlighting, replace_caret_marker,
};
use crate::util::trim_indent;

/// An edit made by the editing action of a suggested refactoring test.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditingStep {
    /// `myFixture.type(text)`.
    Type(String),
    /// `myFixture.performEditorAction(actionId)`.
    EditorAction(&'static str),
}

/// The id of an `IdeActions` constant used by editing actions.
pub fn ide_action_id(constant: &str) -> Result<&'static str, Unsupported> {
    match constant.strip_prefix("IdeActions.").unwrap_or(constant) {
        "ACTION_EDITOR_DELETE" => Ok("EditorDelete"),
        "ACTION_EDITOR_BACKSPACE" => Ok("EditorBackSpace"),
        "ACTION_EDITOR_MOVE_CARET_RIGHT" => Ok("EditorRight"),
        "ACTION_EDITOR_MOVE_CARET_LEFT" => Ok("EditorLeft"),
        "ACTION_EDITOR_ENTER" => Ok("EditorEnter"),
        "MOVE_ELEMENT_LEFT" => Ok("MoveElementLeft"),
        "MOVE_ELEMENT_RIGHT" => Ok("MoveElementRight"),
        other => Err(Unsupported::new(format!("unknown editor action `{other}`"))),
    }
}

/// The edits of an editing lambda made of `myFixture.type(text)`,
/// `myFixture.performEditorAction(IdeActions.X)` and `repeat(n) { ... }` statements.
pub fn editing_steps(body: &[KtChain]) -> Result<Vec<EditingStep>, Unsupported> {
    let mut steps = Vec::new();
    push_editing_steps(body, &mut steps)?;
    Ok(steps)
}

fn push_editing_steps(body: &[KtChain], steps: &mut Vec<EditingStep>) -> Result<(), Unsupported> {
    for chain in body {
        match chain.as_slice() {
            [receiver, call] if receiver.name == "myFixture" && receiver.args.is_empty() => {
                match call.name.as_str() {
                    "type" => steps.push(EditingStep::Type(call.string(0)?.to_owned())),
                    "performEditorAction" => {
                        let Some(KtValue::Other(constant)) = call.positional().next() else {
                            return Err(Unsupported::new(
                                "`performEditorAction` needs an `IdeActions` constant",
                            ));
                        };
                        steps.push(EditingStep::EditorAction(ide_action_id(constant)?));
                    }
                    other => {
                        return Err(Unsupported::new(format!(
                            "unsupported editing call `myFixture.{other}`"
                        )));
                    }
                }
            }
            [call] if call.name == "repeat" => {
                let times = match call.positional().next() {
                    Some(KtValue::Other(times)) => times.parse::<usize>().ok(),
                    _ => None,
                }
                .ok_or_else(|| Unsupported::new("`repeat` needs a literal count"))?;
                let body = call
                    .lambda()
                    .ok_or_else(|| Unsupported::new("`repeat` without a lambda"))?;
                let mut repeated = Vec::new();
                push_editing_steps(body, &mut repeated)?;
                for _ in 0..times {
                    steps.extend(repeated.iter().cloned());
                }
            }
            _ => {
                return Err(Unsupported::new(format!(
                    "unsupported editing statement {chain:?}"
                )));
            }
        }
    }
    Ok(())
}

/// A check of `RsSuggestedRefactoringTestBase`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SuggestedRefactoringCheck {
    /// `doUnavailableTest(initialText) { editingAction }`.
    Unavailable {
        initial_text: String,
        editing: Vec<EditingStep>,
    },
    /// `doTestRename(initialText, textAfterRefactoring, oldName, newName) { editingAction }`.
    Rename {
        initial_text: String,
        text_after_refactoring: String,
        old_name: String,
        new_name: String,
        editing: Vec<EditingStep>,
    },
    /// `doTestChangeSignature(initialText, textAfterRefactoring, usagesName, editingAction,
    /// expectedPresentation)`.
    ChangeSignature {
        initial_text: String,
        text_after_refactoring: String,
        usages_name: String,
        editing: Vec<EditingStep>,
        expected_presentation: Option<String>,
    },
}

impl SuggestedRefactoringCheck {
    /// The check of a corpus call.
    pub fn from_call(call: &Call) -> Result<SuggestedRefactoringCheck, Unsupported> {
        let args = call
            .args
            .iter()
            .map(|arg| {
                Ok(match arg {
                    Arg::Named { name, value } => (Some(name.clone()), kt_value(value)?),
                    arg => (None, kt_value(arg)?),
                })
            })
            .collect::<Result<_, Unsupported>>()?;
        SuggestedRefactoringCheck::from_kotlin(&KtCall {
            name: call.callee.clone(),
            type_args: call.type_args.clone(),
            args,
        })
    }

    /// The check of a call read from Kotlin code, e.g. inside a `withMockedDefaultValues`
    /// lambda.
    pub fn from_kotlin(call: &KtCall) -> Result<SuggestedRefactoringCheck, Unsupported> {
        let positional: Vec<&KtValue> = call.positional().collect();
        let string = |index: usize, name: &str| {
            call.named(name)
                .or_else(|| positional.get(index).copied())
                .and_then(KtValue::as_str)
                .map(str::to_owned)
                .ok_or_else(|| Unsupported::new(format!("`{}` needs a string `{name}`", call.name)))
        };
        let editing = |index: usize, name: &str| match call
            .named(name)
            .or_else(|| positional.get(index).copied())
        {
            Some(KtValue::Lambda(body)) => editing_steps(body),
            _ => Err(Unsupported::new(format!(
                "`{}` needs an editing lambda `{name}`",
                call.name
            ))),
        };
        Ok(match call.name.as_str() {
            "doUnavailableTest" => SuggestedRefactoringCheck::Unavailable {
                initial_text: string(0, "initialText")?,
                editing: editing(1, "editingAction")?,
            },
            "doTestRename" => SuggestedRefactoringCheck::Rename {
                initial_text: string(0, "initialText")?,
                text_after_refactoring: string(1, "textAfterRefactoring")?,
                old_name: string(2, "oldName")?,
                new_name: string(3, "newName")?,
                editing: editing(4, "editingAction")?,
            },
            "doTestChangeSignature" => SuggestedRefactoringCheck::ChangeSignature {
                initial_text: string(0, "initialText")?,
                text_after_refactoring: string(1, "textAfterRefactoring")?,
                usages_name: string(2, "usagesName")?,
                editing: editing(3, "editingAction")?,
                expected_presentation: match call
                    .named("expectedPresentation")
                    .or_else(|| positional.get(4).copied())
                {
                    None => None,
                    Some(KtValue::String(value)) => Some(value.clone()),
                    Some(KtValue::Other(value)) if value == "null" => None,
                    Some(_) => {
                        return Err(Unsupported::new(
                            "`expectedPresentation` is not a string literal",
                        ));
                    }
                },
            },
            other => {
                return Err(Unsupported::new(format!(
                    "`{other}` is not a suggested refactoring check"
                )));
            }
        })
    }

    /// Runs the check; `new_parameter_values` are the expressions mocked for the parameters a
    /// change signature adds (`withMockedDefaultValues`).
    #[track_caller]
    pub fn run(&self, base: &RsTestBase, new_parameter_values: Option<&[String]>) {
        base.run(|fixture| match self {
            SuggestedRefactoringCheck::Unavailable {
                initial_text,
                editing,
            } => {
                inline_file_with_caret(fixture, initial_text);
                let history = edit(fixture, editing);
                let intention = suggested_refactoring_intention(fixture, &history);
                assert!(
                    intention.is_none(),
                    "Refactoring must not be available, found `{}`",
                    intention.unwrap_or_default()
                );
            }
            SuggestedRefactoringCheck::Rename {
                initial_text,
                text_after_refactoring,
                old_name,
                new_name,
                editing,
            } => do_test(
                fixture,
                initial_text,
                &rename_intention_text(old_name, new_name),
                text_after_refactoring,
                editing,
                None,
                new_parameter_values,
            ),
            SuggestedRefactoringCheck::ChangeSignature {
                initial_text,
                text_after_refactoring,
                usages_name,
                editing,
                expected_presentation,
            } => do_test(
                fixture,
                initial_text,
                &change_signature_intention_text(usages_name),
                text_after_refactoring,
                editing,
                expected_presentation.as_deref(),
                new_parameter_values,
            ),
        });
    }
}

fn kt_value(arg: &Arg) -> Result<KtValue, Unsupported> {
    Ok(match arg {
        Arg::String { value } => KtValue::String(value.clone()),
        Arg::Code { text } if text.trim_start().starts_with('{') => {
            KtValue::Lambda(parse_lambda(text)?)
        }
        Arg::Code { text } => KtValue::Other(text.clone()),
        Arg::Literal { value } => KtValue::Other(value.to_string()),
        Arg::Symbol { name } => KtValue::Other(name.clone()),
        other => {
            return Err(Unsupported::new(format!(
                "unsupported suggested refactoring argument {other:?}"
            )));
        }
    })
}

/// `RefactoringBundle.message("suggested.refactoring.rename.intention.text", oldName, newName)`.
pub fn rename_intention_text(old_name: &str, new_name: &str) -> String {
    format!("Rename usages of '{old_name}' to '{new_name}'")
}

/// `RefactoringBundle.message("suggested.refactoring.change.signature.intention.text",
/// usagesName)`.
pub fn change_signature_intention_text(usages_name: &str) -> String {
    format!("Update {usages_name} to reflect signature change")
}

/// `doTest`: configures `initial_text`, edits it, invokes the suggested refactoring named
/// `action_name` and compares the result with `text_after_refactoring`, including the caret
/// position if it has a caret marker.
#[track_caller]
fn do_test(
    fixture: &mut TestFixture,
    initial_text: &str,
    action_name: &str,
    text_after_refactoring: &str,
    editing: &[EditingStep],
    expected_presentation: Option<&str>,
    new_parameter_values: Option<&[String]>,
) {
    inline_file_with_caret(fixture, &trim_indent(&replace_caret_marker(initial_text)));
    let history = edit(fixture, editing);
    let intention =
        suggested_refactoring_intention(fixture, &history).expect("No refactoring available");
    assert_eq!(intention, action_name, "Action name");

    if let Some(expected_presentation) = expected_presentation {
        let hooks = fixture.hooks().clone();
        let change =
            expect_hook(hooks.suggested_signature_change(fixture.db(), fixture.editor(), &history));
        assert_eq!(change.error_level, ErrorLevel::NoErrors);
        assert!(
            change.old_signature != change.new_signature,
            "the signature is unchanged: {:?}",
            change.new_signature
        );
        let presentation = dump_presentation(&change.old_presentation, &change.new_presentation);
        assert_eq!(expected_presentation, presentation.trim());
    }

    let hooks = fixture.hooks().clone();
    fixture.with_editor(|db, editor| {
        expect_hook(hooks.perform_suggested_refactoring(db, editor, &history, new_parameter_values))
    });
    fixture.commit_editor();

    let text_after_refactoring = trim_indent(&replace_caret_marker(text_after_refactoring));
    match text_after_refactoring.find("<caret>") {
        Some(index) => {
            let text = text_after_refactoring.replacen("<caret>", "", 1);
            assert_eq!(text, fixture.file_text());
            assert_eq!(
                TextSize::new(index as u32),
                fixture.caret_offset(),
                "Caret position"
            );
        }
        None => assert_eq!(text_after_refactoring, fixture.file_text()),
    }
}

/// `InlineFile(code).withCaret()`.
#[track_caller]
fn inline_file_with_caret(fixture: &mut TestFixture, code: &str) {
    assert!(
        code.contains("/*caret*/") || code.contains("<caret>"),
        "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
    );
    fixture.inline_main(code);
}

/// `myFixture.testHighlighting(false, false, false, file)` followed by
/// `executeEditingAction`: makes the edits, then commits the document. Returns the texts of
/// the document before each change.
#[track_caller]
fn edit(fixture: &mut TestFixture, editing: &[EditingStep]) -> Vec<String> {
    check_no_errors(fixture);
    let hooks = fixture.hooks().clone();
    let mut history = Vec::new();
    for step in editing {
        match step {
            EditingStep::Type(text) => {
                for c in text.chars() {
                    history.push(fixture.file_text());
                    fixture.with_editor(|db, editor| {
                        expect_hook(hooks.type_text(db, editor, c.encode_utf8(&mut [0; 4])))
                    });
                }
            }
            EditingStep::EditorAction(action_id) => {
                history.push(fixture.file_text());
                fixture.with_editor(|db, editor| {
                    expect_hook(hooks.perform_editor_action(db, editor, action_id))
                });
            }
        }
    }
    fixture.commit_editor();
    history
}

/// `myFixture.testHighlighting(false, false, false, file)`: the file has no errors.
#[track_caller]
fn check_no_errors(fixture: &TestFixture) {
    let annotations = expect_hook(fixture.hooks().highlight(
        fixture.db(),
        fixture.file_id(),
        &fixture.highlight_request(),
    ));
    let actual: Vec<_> = annotations
        .iter()
        .map(crate::harness::annotation_to_marker)
        .collect();
    let check = HighlightCheck {
        check_warnings: false,
        check_infos: false,
        check_weak_warnings: false,
        ignore_extra_highlighting: false,
        extra_tags: Vec::new(),
    };
    check.assert_matches(
        &parse_highlighting(&fixture.file_text(), STANDARD_HIGHLIGHT_TAGS),
        &actual,
    );
}

/// The text of the available intention of the family "Suggested Refactoring".
#[track_caller]
fn suggested_refactoring_intention(fixture: &TestFixture, history: &[String]) -> Option<String> {
    expect_hook(
        fixture
            .hooks()
            .suggested_refactoring(fixture.db(), fixture.editor(), history),
    )
}

/// `SignatureChangePresentationModel.dump()`.
pub fn dump_presentation(old: &[TextFragment], new: &[TextFragment]) -> String {
    let mut out = String::from("Old:\n");
    dump_fragments(&mut out, old, "  ");
    out.push_str("New:\n");
    dump_fragments(&mut out, new, "  ");
    out
}

fn dump_fragments(out: &mut String, fragments: &[TextFragment], indent: &str) {
    for fragment in fragments {
        out.push_str(indent);
        let effect = match fragment {
            TextFragment::Leaf { text, effect, .. } => {
                let _ = write!(out, "'{text}'");
                *effect
            }
            TextFragment::Group { effect, .. } => {
                out.push_str("Group");
                *effect
            }
            TextFragment::LineBreak {
                space_in_horizontal_mode,
                indent_after,
            } => {
                let _ = write!(
                    out,
                    "LineBreak('{space_in_horizontal_mode}', {indent_after})"
                );
                Effect::None
            }
        };
        let property = match effect {
            Effect::None => None,
            Effect::Added => Some("added"),
            Effect::Removed => Some("removed"),
            Effect::Modified => Some("modified"),
            Effect::Moved => Some("moved"),
        };
        if let Some(property) = property {
            let _ = write!(out, " ({property})");
        }
        if let TextFragment::Group { children, .. } = fragment {
            out.push_str(":\n");
            dump_fragments(out, children, &format!("{indent}  "));
        } else {
            out.push('\n');
        }
    }
}

/// `doUnavailableTest`, `doTestRename` and `doTestChangeSignature` of
/// `RsSuggestedRefactoringTestBase`, with the editing action given as a lambda.
pub fn suggested_refactoring_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    SuggestedRefactoringCheck::from_call(ctx.call)?.run(&ctx.base(), None);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_lambdas() {
        let body = parse_lambda(
            r#"{
                repeat(2) {
                    myFixture.performEditorAction(IdeActions.ACTION_EDITOR_DELETE)
                }
                myFixture.type("a: u32")
                myFixture.performEditorAction(IdeActions.MOVE_ELEMENT_LEFT)
            }"#,
        )
        .unwrap();
        assert_eq!(
            editing_steps(&body).unwrap(),
            [
                EditingStep::EditorAction("EditorDelete"),
                EditingStep::EditorAction("EditorDelete"),
                EditingStep::Type("a: u32".to_owned()),
                EditingStep::EditorAction("MoveElementLeft"),
            ]
        );
        assert!(editing_steps(&parse_lambda("{ myFixture.completeBasic() }").unwrap()).is_err());
    }

    #[test]
    fn checks_from_kotlin() {
        let body = parse_lambda(
            r#"{
                doTestChangeSignature("""
                    fn foo(/*caret*/) {}
                """, """
                    fn foo(a: u32) {}
                """, "foo", {
                    myFixture.type("a: u32")
                }, """
                Old:
                  'foo'
                """.trimIndent())
            }"#,
        )
        .unwrap();
        let check = SuggestedRefactoringCheck::from_kotlin(&body[0][0]).unwrap();
        let SuggestedRefactoringCheck::ChangeSignature {
            usages_name,
            editing,
            expected_presentation,
            ..
        } = check
        else {
            panic!("{check:?}");
        };
        assert_eq!(usages_name, "foo");
        assert_eq!(editing, [EditingStep::Type("a: u32".to_owned())]);
        assert_eq!(expected_presentation.as_deref(), Some("Old:\n  'foo'"));
    }

    #[test]
    fn presentation_dump() {
        let fragments = vec![
            TextFragment::leaf("foo"),
            TextFragment::LineBreak {
                space_in_horizontal_mode: String::new(),
                indent_after: true,
            },
            TextFragment::Group {
                children: vec![TextFragment::leaf("a")],
                effect: Effect::Added,
                connection_id: None,
            },
        ];
        assert_eq!(
            dump_presentation(&fragments, &[]),
            "Old:\n  'foo'\n  LineBreak('', true)\n  Group (added):\n    'a'\nNew:\n"
        );
    }
}
