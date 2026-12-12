//! Drivers of the completion test bases.

use rover_core::macros::decl::FragmentKind;
use rover_core::types::ty::{TyFloat, TyInteger, TyPrimitive};

use crate::descriptors::ProjectDescriptor;
use crate::file_tree::file_tree_from_text;
use crate::harness::{
    RsCodeFragmentCompletionTestBase, RsCompletionSortingTestBase, RsCompletionTestBase,
    RsConsoleCompletionTestBase, RsConsoleFoldingTestBase, check_by_text,
    check_by_text_with_live_template,
};
use crate::json_runner::{Arg, Call, DriverContext, Unsupported};
use crate::util::trim_indent;

pub(super) fn completion_sorting_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let non_literal = || Unsupported::new("`doTest` has non-literal expected items");
    let expected = match call.positional().get(1) {
        Some(Arg::Call { callee, args }) if callee == "listOf" => args
            .iter()
            .map(|arg| match arg {
                Arg::Pair { first, second } => first
                    .symbol_name()
                    .zip(second.as_str())
                    .ok_or_else(non_literal),
                _ => Err(non_literal()),
            })
            .collect::<Result<Vec<_>, _>>()?,
        _ => return Err(non_literal()),
    };
    RsCompletionSortingTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_test(call.string(0)?, &expected);
    Ok(())
}

/// The completion test base of the class, `RsCompletionTestBase(defaultFileName)`.
pub fn completion_base(ctx: &DriverContext<'_>) -> RsCompletionTestBase {
    let file_name = match ctx.file.base_classes.first() {
        Some(base) if base == "RsCompletionTestBase" => {
            ctx.file.base_class_strings().first().copied()
        }
        _ => None,
    };
    RsCompletionTestBase::with_file_name(file_name.unwrap_or("main.rs"))
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
}

pub(super) fn completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = completion_base(ctx);
    let variants = |index: usize| -> Result<Vec<&str>, Unsupported> {
        call.positional()
            .get(index)
            .and_then(|it| it.as_strings())
            .ok_or_else(|| Unsupported::new("completion variants are not literal"))
    };
    match call.callee.as_str() {
        "doSingleCompletion" => base.do_single_completion(call.string(0)?, call.string(1)?),
        "doSingleAttributeCompletion" => {
            base.do_single_attribute_completion(call.string(0)?, call.string(1)?)
        }
        "checkAttributeCompletionByFileTree" => {
            base.check_attribute_completion_by_tree(&variants(0)?, call.string(1)?)
        }
        "doSingleCompletionByFileTree" => base.do_single_completion_by_tree(
            &file_tree_from_text(call.string(0)?),
            call.string(1)?,
            true,
        ),
        "doFirstCompletion" => base.do_first_completion(call.string(0)?, call.string(1)?),
        "checkSingleCompletion" => base.check_single_completion(call.string(0)?, call.string(1)?),
        "checkNoCompletion" => base.check_no_completion(call.string(0)?),
        "checkNoCompletionByFileTree" => {
            base.check_no_completion_by_tree(&file_tree_from_text(call.string(0)?))
        }
        "checkContainsCompletion" => base.check_contains_completion(&variants(0)?, call.string(1)?),
        "checkContainsCompletionByFileTree" => base.check_contains_completion_by_tree(
            &variants(0)?,
            &file_tree_from_text(call.string(1)?),
        ),
        "checkNotContainsCompletion" => {
            base.check_not_contains_completion(&variants(0)?, call.string(1)?)
        }
        "checkContainsCompletionPrefixes" => {
            base.check_contains_completion_prefixes(&variants(0)?, call.string(1)?)
        }
        "doSingleCompletionWithLiveTemplate" => base.do_single_completion_with_live_template(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
        ),
        "checkCompletion"
            if call.defined_in.as_deref() == Some("RsKeywordCompletionContributorTest")
                && matches!(call.positional().first(), Some(Arg::Call { .. })) =>
        {
            let before = call.string(1)?;
            let after = call.string(2)?;
            for lookup_string in variants(0)? {
                base.check_completion(
                    lookup_string,
                    before,
                    &after.replace("/*lookup*/", lookup_string),
                    '\n',
                );
            }
        }
        "checkCompletionWithLiveTemplate" => base.check_completion_with_live_template(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
            call.string(3)?,
        ),
        "checkCompletion" => base.check_completion(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
            completion_char(call, 3)?,
        ),
        other => {
            return Err(Unsupported::new(format!(
                "no completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// The `completionChar` argument of a completion helper, `'\n'` by default.
fn completion_char(call: &Call, index: usize) -> Result<char, Unsupported> {
    match call
        .named("completionChar")
        .or_else(|| call.positional().get(index).copied())
    {
        Some(arg) => arg
            .as_char()
            .ok_or_else(|| Unsupported::new(format!("non-literal `completionChar`: {arg:?}"))),
        None => Ok('\n'),
    }
}

/// `RsImplForCompletionTest.checkCompletionInDumbModeOnly(lookupString, before, after,
/// completionChar)`. The class runs once per `runInMode` parameter (`SMART`, `DUMB`); the
/// completion must apply in dumb mode and must not be offered in smart mode.
pub(super) fn completion_in_dumb_mode_only_driver(
    ctx: &DriverContext<'_>,
) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (lookup_string, before, after) = (call.string(0)?, call.string(1)?, call.string(2)?);
    let completion_char = completion_char(call, 3)?;
    for run_in_dumb_mode in [false, true] {
        let mut config = ctx.config.clone();
        config.dumb_mode = Some(config.dumb_mode.unwrap_or(run_in_dumb_mode));
        let base = completion_base(&DriverContext {
            runner: ctx.runner,
            file: ctx.file,
            method: ctx.method,
            call,
            config,
        });
        if run_in_dumb_mode {
            base.check_completion(lookup_string, before, after, completion_char);
        } else {
            base.check_not_contains_completion(&[lookup_string], before);
        }
    }
    Ok(())
}

/// `RsPrimitiveTypeCompletionTest.doTest(text)`: completion contains every integer and float
/// type, `bool`, `str` and `char`.
pub(super) fn primitive_type_completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let names: Vec<&str> = TyInteger::VALUES
        .into_iter()
        .map(TyPrimitive::Integer)
        .chain(TyFloat::VALUES.into_iter().map(TyPrimitive::Float))
        .chain([TyPrimitive::Bool, TyPrimitive::Str, TyPrimitive::Char])
        .map(TyPrimitive::name)
        .collect();
    completion_base(ctx).check_contains_completion(&names, ctx.call.string(0)?);
    Ok(())
}

/// `RsFragmentSpecifierCompletionTest.checkContains(text)` and `checkNotContains(text)`: the
/// completion variants contain all or none of the fragment specifiers (`FragmentKind.kinds`).
pub(super) fn fragment_specifier_completion_driver(
    ctx: &DriverContext<'_>,
) -> Result<(), Unsupported> {
    let kinds: Vec<&str> = FragmentKind::kinds().collect();
    let base = completion_base(ctx);
    match ctx.call.callee.as_str() {
        "checkContains" => base.check_contains_completion(&kinds, ctx.call.string(0)?),
        "checkNotContains" => base.check_not_contains_completion(&kinds, ctx.call.string(0)?),
        other => {
            return Err(Unsupported::new(format!(
                "no fragment specifier completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RsLambdaExprCompletionTest.doTest(before, after)` and
/// `doTestWithTemplate(before, toType, after)`: completes the lambda variant `|| {}` with `\n`.
pub(super) fn lambda_expr_completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = completion_base(ctx);
    let check_completion = |fixture: &mut crate::fixture::TestFixture| {
        RsCompletionTestBase::complete_and_select_presentable(fixture, "|| {}", '\n');
    };
    match call.callee.as_str() {
        "doTest" => {
            let before = trim_indent(call.string(0)?);
            let after = trim_indent(call.string(1)?);
            base.run(|fixture| {
                check_by_text(fixture, &before, &after, "main.rs", check_completion);
            });
        }
        "doTestWithTemplate" => {
            let before = trim_indent(call.string(0)?);
            let to_type = call.string(1)?;
            let after = trim_indent(call.string(2)?);
            base.run(|fixture| {
                check_by_text_with_live_template(
                    fixture,
                    &before,
                    &after,
                    to_type,
                    "main.rs",
                    check_completion,
                );
            });
        }
        other => {
            return Err(Unsupported::new(format!(
                "no lambda completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RsConsoleFoldingTestBase.doFoldingTest(tree, text)`.
pub(super) fn console_folding_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    RsConsoleFoldingTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_folding_test(ctx.call.string(0)?, ctx.call.string(1)?);
    Ok(())
}

/// `RsConsoleCompletionTestBase.checkContainsCompletion(*commands, variants)` and
/// `checkSingleCompletion(previousCommands, lastCommandBefore, lastCommandAfter)`. The base
/// class is annotated with `@ProjectDescriptor(WithStdlibRustProjectDescriptor::class)`.
pub(super) fn console_completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let mut config = ctx.config.clone();
    let has_descriptor = ctx
        .file
        .class_annotations
        .iter()
        .chain(&ctx.method.annotations)
        .any(|it| it.name == "ProjectDescriptor");
    if !has_descriptor {
        config.descriptor = ProjectDescriptor::WithStdlib;
    }
    let base = RsConsoleCompletionTestBase::new()
        .with_config(config)
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "checkContainsCompletion" => {
            let commands = call
                .positional()
                .into_iter()
                .map(|it| {
                    it.as_str()
                        .ok_or_else(|| Unsupported::new("console commands are not literal"))
                })
                .collect::<Result<Vec<_>, _>>()?;
            let variants = call
                .named("variants")
                .and_then(Arg::as_strings)
                .ok_or_else(|| Unsupported::new("completion variants are not literal"))?;
            if commands.is_empty() {
                return Err(Unsupported::new(
                    "`checkContainsCompletion` without commands",
                ));
            }
            base.check_contains_completion(&commands, &variants);
        }
        "checkSingleCompletion" => {
            base.check_single_completion(call.string(0)?, call.string(1)?, call.string(2)?)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no console completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RsCodeFragmentCompletionTestBase.checkContainsCompletion(context, fragment, variant)` and
/// `checkNotContainsCompletion(context, fragment, variant)`; the subclasses pass the
/// constructor of their code fragments to the base class.
pub(super) fn code_fragment_completion_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let constructor = ctx
        .file
        .base_class_args
        .first()
        .and_then(Arg::as_code)
        .and_then(|it| it.trim().strip_prefix("::"))
        .ok_or_else(|| Unsupported::new("the fragment constructor is not a reference"))?;
    let call = ctx.call;
    let base = RsCodeFragmentCompletionTestBase::new(constructor)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    let (context, fragment, variant) = (call.string(0)?, call.string(1)?, call.string(2)?);
    match call.callee.as_str() {
        "checkContainsCompletion" => base.check_contains_completion(context, fragment, variant),
        "checkNotContainsCompletion" => {
            base.check_not_contains_completion(context, fragment, variant)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no code fragment completion driver for `{other}`"
            )));
        }
    }
    Ok(())
}
