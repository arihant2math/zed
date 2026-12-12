//! Drivers of the postfix template, intention, refactoring and typing test bases.

use rover_cargo::project::workspace::FeatureState;
use rover_ide::framework::InlayHintKind;
use rover_ide::refactoring::inline_value::InlineValueMode;

use crate::golden::dirs;
use crate::harness::{
    CargoTomlLineMarkerProviderTestBase, ExtractFunctionAnswers, ImplementMemberSelection,
    RsExtractFunctionTestBase, RsFormatterTestBase, RsGenerateBaseTest, RsImplementMembersTestBase,
    RsInlayHintsTestBase, RsInlayParameterHintsTestBase, RsInlineTestBase, RsInlineValueTestBase,
    RsIntentionTestBase, RsJoinLinesHandlerTestBase, RsLineMarkerProviderTestBase,
    RsMoveTopLevelItemsTestBase, RsPostfixTemplateTestBase, RsRenameTestBase,
    RsSmartEnterProcessorTestBase, RsStatementUpDownMoverTestBase, RsSurrounderTestBase,
    RsTypingTestBase, StructMemberSelection,
};
use crate::json_runner::{Arg, Call, DriverContext, Unsupported};

/// `RsPostfixTemplateTest(postfixTemplateClass, postfixTemplateName)`: the template class and
/// name passed to the constructor.
pub(super) fn postfix_template_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (template_class, template_name) = match ctx.file.base_class_args.as_slice() {
        [class @ Arg::Symbol { .. }, rest @ ..] if rest.len() <= 1 => {
            let class = class.symbol_name().expect("invariant: a symbol has a name");
            let name = match rest.first() {
                Some(name) => Some(name.as_str().ok_or_else(|| {
                    Unsupported::new("postfix template name is not a string literal")
                })?),
                None => None,
            };
            (class, name)
        }
        _ => {
            return Err(Unsupported::new(
                "postfix template class is not a constructor argument",
            ));
        }
    };
    let check_syntax_errors = |index: usize| -> Result<bool, Unsupported> {
        let arg = call
            .named("checkSyntaxErrors")
            .or_else(|| call.positional().get(index).copied());
        match arg {
            Some(arg) => arg
                .as_bool()
                .ok_or_else(|| Unsupported::new("`checkSyntaxErrors` is not a boolean literal")),
            None => Ok(true),
        }
    };
    let base = RsPostfixTemplateTestBase::new(template_class, template_name)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "doTest" => base.do_test(call.string(0)?, call.string(1)?, check_syntax_errors(2)?),
        "doTestWithLiveTemplate" => base.do_test_with_live_template(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
            check_syntax_errors(3)?,
        ),
        "doTestNotApplicable" => base.do_test_not_applicable(call.string(0)?),
        other => {
            return Err(Unsupported::new(format!(
                "no postfix template driver for `{other}`"
            )));
        }
    }
    Ok(())
}

pub(super) fn intention_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let intention = ctx
        .file
        .base_class_symbols()
        .first()
        .copied()
        .ok_or_else(|| Unsupported::new("intention class is not a constructor argument"))?;
    let file_name = if call.defined_in.as_deref() == Some("CargoTomlIntentionTestBase") {
        "Cargo.toml"
    } else {
        let index = match call.callee.as_str() {
            "doAvailableTest" | "doAvailableTestWithLiveTemplate" => Some(3),
            "doAvailableSymmetricTest" | "doTest" | "checkAutoImportVariantsByText" => None,
            _ => Some(1),
        };
        match call
            .named("fileName")
            .or_else(|| index.and_then(|index| call.positional().get(index).copied()))
        {
            Some(arg) => arg
                .as_str()
                .ok_or_else(|| Unsupported::new(format!("non-literal `fileName`: {arg:?}")))?,
            None => "main.rs",
        }
    };
    let base = RsIntentionTestBase::new(intention)
        .in_file(file_name)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "doAvailableTest" => base.do_available_test_with_preview(
            call.string(0)?,
            call.string(1)?,
            call.named("preview")
                .or_else(|| call.positional().get(2).copied())
                .and_then(Arg::as_str),
        ),
        "doAvailableSymmetricTest" => {
            base.do_available_symmetric_test(call.string(0)?, call.string(1)?)
        }
        "doAvailableTestWithLiveTemplate" => base.do_available_test_with_live_template(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
        ),
        "doUnavailableTest" => base.do_unavailable_test(call.string(0)?),
        "checkAutoImportVariantsByText" => {
            let expected_elements = call
                .positional()
                .get(1)
                .and_then(|it| it.as_strings())
                .ok_or_else(|| Unsupported::new("the expected elements are not literal"))?;
            base.check_auto_import_variants_by_text(call.string(0)?, &expected_elements)
        }
        "doTest" if intention == "AddFmtStringArgumentIntention" => {
            let fragment_text = match call
                .named("fragmentText")
                .or_else(|| call.positional().get(2).copied())
            {
                Some(arg) => arg.as_str().ok_or_else(|| {
                    Unsupported::new(format!("non-literal `fragmentText`: {arg:?}"))
                })?,
                None => "x",
            };
            base.do_add_fmt_string_argument_test(call.string(0)?, call.string(1)?, fragment_text)
        }
        "doTest" if intention == "ToggleFeatureIntention" => {
            base.do_toggle_feature_test(call.string(0)?, call.string(1)?, feature_state(call, 2)?)
        }
        "checkAvailableInSelectionOnly" => base.check_available_in_selection_only(call.string(0)?),
        "doAvailableTestWithFileTreeComplete" => {
            base.do_available_test_with_file_tree(call.string(0)?, call.string(1)?)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no intention driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// The `index`-th positional argument as a `FeatureState` constant.
fn feature_state(call: &Call, index: usize) -> Result<FeatureState, Unsupported> {
    match call.positional().get(index).and_then(|it| it.symbol_name()) {
        Some("Enabled") => Ok(FeatureState::Enabled),
        Some("Disabled") => Ok(FeatureState::Disabled),
        _ => Err(Unsupported::new(format!(
            "`{}` needs a `FeatureState` argument #{index}",
            call.callee
        ))),
    }
}

/// The mock dialog answers of `RsExtractFunctionTest.doTest(code, expected, name, pub,
/// noSelected, mutabilityOverride)`.
fn extract_function_answers(call: &Call) -> Result<ExtractFunctionAnswers, Unsupported> {
    let bad = |what: &str| Unsupported::new(format!("`doTest` has a non-literal `{what}`"));
    let positional = call.positional();
    let public = match call.named("pub").or_else(|| positional.get(3).copied()) {
        Some(arg) => arg.as_bool().ok_or_else(|| bad("pub"))?,
        None => false,
    };
    let no_selected = match call
        .named("noSelected")
        .or_else(|| positional.get(4).copied())
    {
        Some(arg) => arg
            .as_strings()
            .ok_or_else(|| bad("noSelected"))?
            .into_iter()
            .map(str::to_owned)
            .collect(),
        None => Vec::new(),
    };
    let mutability_override = match call
        .named("mutabilityOverride")
        .or_else(|| positional.get(5).copied())
    {
        Some(Arg::Call { callee, args }) if callee == "mapOf" => args
            .iter()
            .map(|it| match it {
                Arg::Pair { first, second } => {
                    Some((first.as_str()?.to_owned(), second.as_bool()?))
                }
                _ => None,
            })
            .collect::<Option<Vec<_>>>()
            .ok_or_else(|| bad("mutabilityOverride"))?,
        Some(_) => return Err(bad("mutabilityOverride")),
        None => Vec::new(),
    };
    Ok(ExtractFunctionAnswers {
        name: call.string(2)?.to_owned(),
        public,
        no_selected,
        mutability_override,
    })
}

pub(super) fn rename_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = RsRenameTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    let new_name = call.string(0)?;
    match call.callee.as_str() {
        "doTest" => base.do_test(new_name, call.string(1)?, call.string(2)?),
        "doTestByFileTree" => base.do_test_by_file_tree(new_name, call.string(1)?, call.string(2)?),
        "doTestWithConflicts" => {
            let conflicts = call
                .positional()
                .get(2)
                .and_then(|it| it.as_strings())
                .ok_or_else(|| {
                    Unsupported::new("`doTestWithConflicts` has non-literal conflicts")
                })?;
            base.do_test_with_conflicts(new_name, call.string(1)?, &conflicts)
        }
        other => return Err(Unsupported::new(format!("no rename driver for `{other}`"))),
    }
    Ok(())
}

/// The `mode` of `RsInlineValueTest.doTest`, `InlineAllAndRemoveOriginal` by default.
fn inline_value_mode(call: &Call) -> Result<InlineValueMode, Unsupported> {
    let Some(mode) = call
        .named("mode")
        .or_else(|| call.positional().get(2).copied())
    else {
        return Ok(InlineValueMode::InlineAllAndRemoveOriginal);
    };
    match mode.symbol_name() {
        Some("InlineThisOnly") => Ok(InlineValueMode::InlineThisOnly),
        Some("InlineAllAndKeepOriginal") => Ok(InlineValueMode::InlineAllAndKeepOriginal),
        Some("InlineAllAndRemoveOriginal") => Ok(InlineValueMode::InlineAllAndRemoveOriginal),
        _ => Err(Unsupported::new(format!(
            "unknown inline value mode `{mode:?}`"
        ))),
    }
}

/// `doComplexTest(before)` of `RsAngleBraceTypedHandlerTest` and
/// `RsAttributeParenthesisTypedHandlerTest`: types `open` and deletes it again, both at the top
/// level and inside an item (where `close` is paired), and inside a string literal and comment
/// (where it is not).
fn pair_complex_test(base: &RsTypingTestBase, before: &str, open: char, close: char) {
    let type_delete = |before: &str, after: &str, surroundings: &str| {
        let before = surroundings.replace("<code>", before);
        let after = surroundings.replace("<code>", after);
        base.do_test_by_text(&before, &after, open);
        base.do_test_by_text(&after, &before, '\u{8}');
    };
    let with_close = before.replace("<caret>", &format!("{open}<caret>{close}"));
    type_delete(before, &with_close, "<code>");
    type_delete(before, &with_close, "mod Foo { <code> }");
    let without_close = before.replace("<caret>", &format!("{open}<caret>"));
    type_delete(before, &without_close, r#"fn main() { let _ = "<code>" }"#);
    type_delete(before, &without_close, "fn main() { /* <code> */ }");
}

pub(super) fn editing_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let config = ctx.config.clone();
    let name = ctx.method.name.as_str();
    let class_is = |class: &str| ctx.file.class_chain().any(|it| it == class);
    match call.callee.as_str() {
        "doTest" if class_is("RsInlineTestBase") => RsInlineTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        "doUnavailableTest" if class_is("RsInlineTestBase") => RsInlineTestBase::new()
            .with_config(config)
            .named(name)
            .do_unavailable_test(call.string(0)?),
        "expectError" if class_is("RsInlineTestBase") => {
            let exception = call
                .type_args
                .first()
                .map(|it| it.rsplit('.').next().unwrap_or(it));
            if exception != Some("RefactoringErrorHintException") {
                return Err(Unsupported::new(format!(
                    "`expectError` with exception {exception:?}"
                )));
            }
            RsInlineTestBase::new()
                .with_config(config)
                .named(name)
                .expect_error(call.string(0)?)
        }
        "doTest" if class_is("RsInlineValueTest") => RsInlineValueTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?, inline_value_mode(call)?),
        "checkError" if class_is("RsInlineValueTest") => RsInlineValueTestBase::new()
            .with_config(config)
            .named(name)
            .check_error(call.string(0)?, call.string(1)?),
        "doTest" if class_is("RsExtractFunctionTest") => RsExtractFunctionTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(
                call.string(0)?,
                call.string(1)?,
                &extract_function_answers(call)?,
            ),
        "doTest" if class_is("RsMoveTopLevelItemsTestBase") => RsMoveTopLevelItemsTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        "doTestCreateFile" if class_is("RsMoveTopLevelItemsTestBase") => {
            RsMoveTopLevelItemsTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_create_file(call.string(0)?, call.string(1)?, call.string(2)?)
        }
        "doTestConflictsError" if class_is("RsMoveTopLevelItemsTestBase") => {
            RsMoveTopLevelItemsTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_conflicts_error(call.string(0)?)
        }
        "doTestNoConflicts" if class_is("RsMoveTopLevelItemsTestBase") => {
            RsMoveTopLevelItemsTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_no_conflicts(call.string(0)?)
        }
        "doTest" if class_is("ImplementMembersHandlerTest") => {
            let chooser = implement_member_selections(call)?;
            RsImplementMembersTestBase::new()
                .with_config(config)
                .named(name)
                .do_test(call.string(0)?, &chooser, call.string(2)?)
        }
        "doTest" if class_is("RsGenerateBaseTest") => {
            let chooser = struct_member_selections(call)?;
            generate_base(ctx)?.with_config(config).named(name).do_test(
                call.string(0)?,
                &chooser,
                call.string(2)?,
            )
        }
        "doUnavailableTest" if class_is("RsGenerateBaseTest") => generate_base(ctx)?
            .with_config(config)
            .named(name)
            .do_unavailable_test(call.string(0)?),
        "doTest" if class_is("RsJoinLinesHandlerTestBase") => RsJoinLinesHandlerTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        "doTest" if class_is("RsSmartEnterProcessorTest") => RsSmartEnterProcessorTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        "doTestRaw" => RsJoinLinesHandlerTestBase::new()
            .with_config(config)
            .named(name)
            .do_test_raw(call.string(0)?, call.string(1)?),
        "doTest" | "doTestNotApplicable" if class_is("RsSurrounderTestBase") => {
            let surrounder = ctx
                .file
                .base_class_args
                .first()
                .and_then(|it| match it {
                    Arg::Call { callee, .. } => Some(callee.as_str()),
                    other => other.symbol_name(),
                })
                .ok_or_else(|| Unsupported::new("surrounder is not a constructor argument"))?;
            let base = RsSurrounderTestBase::new(surrounder)
                .with_config(config)
                .named(name);
            if call.callee == "doTestNotApplicable" {
                base.do_test_not_applicable(call.string(0)?)
            } else {
                base.do_test(call.string(0)?, call.string(1)?)
            }
        }
        "doTestByText" if class_is("RsTypingTestBase") => {
            let c = call
                .positional()
                .get(2)
                .and_then(|it| it.as_char())
                .unwrap_or('\n');
            RsTypingTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_by_text(call.string(0)?, call.string(1)?, c)
        }
        "doTest" if class_is("RsRawLiteralHashesBalancerTest") => {
            let (before, after) = (call.string(0)?, call.string(1)?);
            let base = RsTypingTestBase::new().with_config(config).named(name);
            base.do_test_by_text(before, after, '#');
            base.do_test_by_text(after, before, '\u{8}');
        }
        "doComplexTest" if class_is("RsAngleBraceTypedHandlerTest") => pair_complex_test(
            &RsTypingTestBase::new().with_config(config).named(name),
            call.string(0)?,
            '<',
            '>',
        ),
        "doComplexTest" if class_is("RsAttributeParenthesisTypedHandlerTest") => pair_complex_test(
            &RsTypingTestBase::new().with_config(config).named(name),
            call.string(0)?,
            '(',
            ')',
        ),
        "doTest" if class_is("RsBraceMatcherTest") => {
            let c = call
                .positional()
                .get(1)
                .and_then(|it| it.as_char())
                .ok_or_else(|| Unsupported::new("`doTest` has a non-literal typed char"))?;
            RsTypingTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_type_verbatim(call.string(0)?, c, call.string(2)?)
        }
        "doMatch" if class_is("RsBraceMatcherTest") => RsTypingTestBase::new()
            .with_config(config)
            .named(name)
            .do_match(call.string(0)?, call.string(1)?),
        "noMatch" if class_is("RsBraceMatcherTest") => RsTypingTestBase::new()
            .with_config(config)
            .named(name)
            .do_no_match(call.string(0)?),
        "doDoctestTestByText" if class_is("RsEnterInLineCommentHandlerTest") => {
            RsTypingTestBase::new()
                .with_config(config)
                .named(name)
                .do_doctest_test_by_text(call.string(0)?, call.string(1)?)
        }
        "doTest" if class_is("RsEnterInStringLiteralHandlerTest") => RsTypingTestBase::new()
            .with_config(config)
            .named(name)
            .do_test_enter_with_caret(call.string(0)?, call.string(1)?),
        "doTest" if call.defined_in.as_deref() == Some("RsTypingTestBase") => {
            let data_path = ctx
                .file
                .overridden_string_property("dataPath")
                .ok_or_else(|| Unsupported::new("`doTest` without a literal `dataPath`"))?;
            let c = match call.positional().first() {
                Some(arg) => arg
                    .as_char()
                    .ok_or_else(|| Unsupported::new("`doTest` has a non-literal typed char"))?,
                None => '\n',
            };
            RsTypingTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_by_file(&data_path, name, c)
        }
        "doTestByText" if class_is("CargoTomlLineMarkerProviderTestBase") => {
            CargoTomlLineMarkerProviderTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_by_text(call.string(0)?)
        }
        "doTest" if class_is("CargoExecutableRunLineMarkerContributorTest") => {
            RsLineMarkerProviderTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_from_file(call.string(0)?, call.string(1)?)
        }
        "doTest" if class_is("CargoFeatureLineMarkerProviderTest") => {
            RsLineMarkerProviderTestBase::new()
                .with_config(config)
                .named(name)
                .do_cargo_feature_toggle_test(call.string(0)?, call.string(1)?)
        }
        "doTest" if class_is("RsMethodLineSeparatorProviderTest") => {
            let show_method_separator = match call
                .named("showMethodSeparator")
                .or_else(|| call.positional().get(1).copied())
            {
                Some(arg) => arg.as_bool().ok_or_else(|| {
                    Unsupported::new("`doTest` has a non-literal `showMethodSeparator`")
                })?,
                None => true,
            };
            RsLineMarkerProviderTestBase::new()
                .with_config(config)
                .named(name)
                .do_method_separator_test(call.string(0)?, show_method_separator)
        }
        "doTestByText" if class_is("RsLineMarkerProviderTestBase") => {
            RsLineMarkerProviderTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_by_text(call.string(0)?)
        }
        "doTest" if class_is("RsItemUpDownMoverTest") => RsStatementUpDownMoverTestBase::new()
            .with_config(config)
            .named(name)
            .do_item_test(call.string(0)?, call.string(1)?),
        "moveDown" | "moveUp" | "moveDownAndBackUp" => {
            let base = RsStatementUpDownMoverTestBase::new()
                .with_config(config)
                .named(name);
            let before = call.string(0)?;
            let after = call.optional_string(1).unwrap_or(before);
            match call.callee.as_str() {
                "moveDown" => base.move_down(before, after),
                "moveUp" => base.move_up(before, after),
                _ => base.move_down_and_back_up(before, after),
            }
        }
        "doTextTest" => RsFormatterTestBase::new()
            .with_config(config)
            .named(name)
            .do_text_test(call.string(0)?, call.string(1)?),
        "checkNotChanged" => RsFormatterTestBase::new()
            .with_config(config)
            .named(name)
            .check_not_changed(call.string(0)?),
        "doTest" if class_is("RsFormatterTestBase") && call.positional().is_empty() => {
            let base_path = ctx
                .file
                .overridden_string_function("getBasePath")
                .unwrap_or(dirs::FORMATTER);
            RsFormatterTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_in(base_path, name)
        }
        "checkByText" if class_is("RsInlayTypeHintsTestBase") => {
            let kind = match ctx.file.base_class_symbols().as_slice() {
                ["RsInlayTypeHintsProvider"] => InlayHintKind::Type,
                ["RsChainMethodTypeHintsProvider"] => InlayHintKind::Chaining,
                ["RsInlayValueHintsProvider"] => InlayHintKind::Other,
                symbols => {
                    return Err(Unsupported::new(format!(
                        "no inlay hints provider for {symbols:?}"
                    )));
                }
            };
            RsInlayHintsTestBase::new(kind)
                .with_config(config)
                .named(name)
                .check_by_text(call.string(0)?)
        }
        "doTest" if class_is("RsChainMethodTypeHintsProviderTest") => {
            let show_same_consecutive_types = match call
                .named("showSameConsecutiveTypes")
                .or_else(|| call.positional().get(1).copied())
            {
                Some(arg) => arg.as_bool().ok_or_else(|| {
                    Unsupported::new("`showSameConsecutiveTypes` is not a boolean literal")
                })?,
                None => true,
            };
            RsInlayHintsTestBase::new(rover_ide::framework::InlayHintKind::Chaining)
                .with_config(config)
                .named(name)
                .check_chain_method_hints(call.string(0)?, show_same_consecutive_types)
        }
        "checkByText" if class_is("RsInlayParameterHintsProviderTest") => {
            let smart = match call
                .named("smart")
                .or_else(|| call.positional().get(1).copied())
            {
                Some(arg) => arg
                    .as_bool()
                    .ok_or_else(|| Unsupported::new("`smart` is not a boolean literal"))?,
                None => true,
            };
            RsInlayParameterHintsTestBase::new()
                .with_config(config)
                .named(name)
                .check_by_text(call.string(0)?, smart)
        }
        other => return Err(Unsupported::new(format!("no editing driver for `{other}`"))),
    }
    Ok(())
}

/// The `listOf(ImplementMemberSelection(member, byDefault, isSelected = byDefault), ...)`
/// argument of `ImplementMembersHandlerTest.doTest`.
fn implement_member_selections(call: &Call) -> Result<Vec<ImplementMemberSelection>, Unsupported> {
    let not_literal = || Unsupported::new("the member chooser rows are not literal");
    let Some(Arg::Call { callee, args }) = call.positional().get(1).copied() else {
        return Err(not_literal());
    };
    if !matches!(callee.as_str(), "listOf" | "emptyList") {
        return Err(not_literal());
    }
    args.iter()
        .map(|row| {
            let Arg::Call { callee, args } = row else {
                return Err(not_literal());
            };
            if callee != "ImplementMemberSelection" {
                return Err(not_literal());
            }
            let mut member = None;
            let mut by_default = None;
            let mut is_selected = None;
            let mut position = 0;
            for arg in args {
                let (slot, value) = match arg {
                    Arg::Named { name, value } => (name.as_str(), value.as_ref()),
                    value => {
                        position += 1;
                        match position {
                            1 => ("member", value),
                            2 => ("byDefault", value),
                            3 => ("isSelected", value),
                            _ => return Err(not_literal()),
                        }
                    }
                };
                match slot {
                    "member" => member = Some(value.as_str().ok_or_else(not_literal)?),
                    "byDefault" => by_default = Some(value.as_bool().ok_or_else(not_literal)?),
                    "isSelected" => is_selected = Some(value.as_bool().ok_or_else(not_literal)?),
                    _ => return Err(not_literal()),
                }
            }
            let (Some(member), Some(by_default)) = (member, by_default) else {
                return Err(not_literal());
            };
            Ok(ImplementMemberSelection::new(member, by_default)
                .selected(is_selected.unwrap_or(by_default)))
        })
        .collect()
}

/// `RsGenerateBaseTest` with the `generateId` the class overrides.
fn generate_base(ctx: &DriverContext<'_>) -> Result<RsGenerateBaseTest, Unsupported> {
    let generate_id = ctx
        .file
        .overridden_string_property("generateId")
        .ok_or_else(|| Unsupported::new("`generateId` is not a string literal"))?;
    Ok(RsGenerateBaseTest::new(&generate_id))
}

/// The `listOf(MemberSelection(member, isSelected = true), ...)` argument of
/// `RsGenerateBaseTest.doTest`.
fn struct_member_selections(call: &Call) -> Result<Vec<StructMemberSelection>, Unsupported> {
    let not_literal = || Unsupported::new("the member chooser rows are not literal");
    let Some(Arg::Call { callee, args }) = call.positional().get(1).copied() else {
        return Err(not_literal());
    };
    if !matches!(callee.as_str(), "listOf" | "emptyList") {
        return Err(not_literal());
    }
    args.iter()
        .map(|row| {
            let Arg::Call { callee, args } = row else {
                return Err(not_literal());
            };
            if callee != "MemberSelection" {
                return Err(not_literal());
            }
            let mut member = None;
            let mut is_selected = None;
            let mut position = 0;
            for arg in args {
                let (slot, value) = match arg {
                    Arg::Named { name, value } => (name.as_str(), value.as_ref()),
                    value => {
                        position += 1;
                        match position {
                            1 => ("member", value),
                            2 => ("isSelected", value),
                            _ => return Err(not_literal()),
                        }
                    }
                };
                match slot {
                    "member" => member = Some(value.as_str().ok_or_else(not_literal)?),
                    "isSelected" => is_selected = Some(value.as_bool().ok_or_else(not_literal)?),
                    _ => return Err(not_literal()),
                }
            }
            let member = member.ok_or_else(not_literal)?;
            Ok(StructMemberSelection::new(
                member,
                is_selected.unwrap_or(true),
            ))
        })
        .collect()
}
