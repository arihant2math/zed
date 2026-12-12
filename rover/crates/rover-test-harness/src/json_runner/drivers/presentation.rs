//! Drivers of the line marker, presentation, code vision, TODO and parameter info test bases.

use crate::harness::{
    CargoTomlLineMarkerProviderTestBase, CodeVisionTestCase, RsDocumentationTestBase,
    RsFoldingTestBase, RsHighlightUsagesTestBase, RsLineMarkerProviderTestBase,
    RsParameterInfoHandlerTestBase, RsQuickDefinitionTestBase, RsResolveLinkTestBase,
    RsStdlibResolveLinkTestBase, TodoItemsTestCase,
};
use crate::hooks::{DocLinkContext, ParameterInfoHandlerKind};
use crate::json_runner::{Arg, DriverContext, Unsupported};
use crate::test_wrapping::TestWrapping;
use crate::util::trim_indent;

/// `CargoCrateDocLineMarkerProviderTest.doTest(source, vararg expectedUrls)` and
/// `doCustomUrlTest(source, docBaseUrl, vararg expectedUrls)`.
pub(super) fn cargo_crate_doc_line_marker_driver(
    ctx: &DriverContext<'_>,
) -> Result<(), Unsupported> {
    let call = ctx.call;
    let strings = |from: usize| -> Result<Vec<&str>, Unsupported> {
        call.positional()
            .into_iter()
            .skip(from)
            .map(|it| {
                it.as_str().ok_or_else(|| {
                    Unsupported::new(format!("`{}` needs string arguments", call.callee))
                })
            })
            .collect()
    };
    let base = CargoTomlLineMarkerProviderTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    match call.callee.as_str() {
        "doTest" => base.do_crate_doc_test(call.string(0)?, &strings(1)?),
        "doCustomUrlTest" => {
            base.do_crate_doc_custom_url_test(call.string(0)?, call.string(1)?, &strings(2)?)
        }
        other => return Err(Unsupported::new(format!("unknown helper `{other}`"))),
    }
    Ok(())
}

/// `RsImplsLineMarkerProviderTest.doPopupTest(code, vararg expectedItems)`.
pub(super) fn impls_line_marker_popup_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let expected_items = call
        .positional()
        .into_iter()
        .skip(1)
        .map(|it| {
            it.as_str()
                .ok_or_else(|| Unsupported::new("`doPopupTest` needs string arguments"))
        })
        .collect::<Result<Vec<_>, _>>()?;
    RsLineMarkerProviderTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_popup_test(call.string(0)?, &expected_items);
    Ok(())
}

pub(super) fn presentation_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let config = ctx.config.clone();
    let name = ctx.method.name.as_str();
    match (ctx.file.class.as_str(), call.callee.as_str()) {
        ("RsQuickDocumentationTest", "doTest") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.optional_string(1)),
        ("RsQuickDocumentationTest", "doTestRegex") if call.positional().len() == 2 => {
            RsDocumentationTestBase::new()
                .with_config(config)
                .named(name)
                .do_test_regex(call.string(0)?, call.string(1)?)
        }
        ("RsCodeHighlightingInQuickDocumentationTest", "doTest") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_highlighted_test(call.string(0)?, call.string(1)?),
        (_, "doUrlTestByText") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_url_test_by_text(call.string(0)?, call.optional_string(1)),
        (_, "doUrlTestByFileTree") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_url_test_by_file_tree(call.string(0)?, call.optional_string(1)),
        ("RsExternalDocUrlTest", "doCustomUrlTestByFileTree") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_custom_url_test_by_file_tree(call.string(0)?, call.string(1)?, call.string(2)?),
        ("RsRenderedDocumentationTest", "doTest") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_rendered_test(call.string(0)?, call.optional_string(1)),
        ("RsResolveLinkTest", "doTest") => RsResolveLinkTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        ("RsStdlibResolveLinkTest", "doTest") => {
            let context = match call.positional().get(3) {
                None => DocLinkContext::NamedElement,
                Some(arg) => match arg.as_code() {
                    Some("RsNamedElement::class.java") => DocLinkContext::NamedElement,
                    Some("PsiElement::class.java") => DocLinkContext::Leaf,
                    _ => {
                        return Err(Unsupported::new(format!(
                            "unsupported `doTest` PSI class {arg:?}"
                        )));
                    }
                },
            };
            RsStdlibResolveLinkTestBase::new()
                .with_config(config)
                .named(name)
                .do_test(
                    call.string(0)?,
                    call.string(1)?,
                    call.optional_string(2)
                        .unwrap_or(RsStdlibResolveLinkTestBase::DEFAULT_TEXT),
                    context,
                )
        }
        ("RsQuickDefinitionTest", "doTest") => RsQuickDefinitionTestBase::new()
            .with_config(config)
            .named(name)
            .do_test(call.string(0)?, call.string(1)?),
        ("RsQuickNavigationInfoTest", "doTest") => RsDocumentationTestBase::new()
            .with_config(config)
            .named(name)
            .do_quick_navigation_test(call.string(0)?, call.string(1)?),
        ("RsHighlightExitPointsHandlerFactoryTest", "doTest") => {
            let usages = (1..call.positional().len())
                .map(|index| call.string(index))
                .collect::<Result<Vec<_>, _>>()?;
            RsHighlightUsagesTestBase::new()
                .with_config(config)
                .named(name)
                .do_test(call.string(0)?, &usages)
        }
        ("RsHighlightAwaitHandlerFactoryTest", "doTest") => {
            let lines = call
                .positional()
                .iter()
                .skip(1)
                .map(|arg| match arg {
                    Arg::Literal { value } => value
                        .as_u64()
                        .map(|line| line as usize)
                        .ok_or_else(|| Unsupported::new(format!("bad line number {value}"))),
                    other => Err(Unsupported::new(format!("bad line number {other:?}"))),
                })
                .collect::<Result<Vec<_>, _>>()?;
            RsHighlightUsagesTestBase::new()
                .with_config(config)
                .named(name)
                .do_await_test(call.string(0)?, &lines)
        }
        ("RsFoldingBuilderTest", "doTest") if call.positional().is_empty() => {
            RsFoldingTestBase::new()
                .with_config(config)
                .named(name)
                .do_test(name)
        }
        (class, callee) => {
            return Err(Unsupported::new(format!(
                "no presentation driver for `{class}.{callee}`"
            )));
        }
    }
    Ok(())
}

/// The `doTest(text)` helpers of the code vision tests:
/// `testProviders(text.trimIndent(), "main.rs", <the provider's group>)`,
/// `RsReferenceCodeVisionTest` with the `org.rust.code.vision.usage.slow` registry key set.
pub(super) fn code_vision_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let (group_id, slow_usages) = match ctx.file.class.as_str() {
        "RsImplementationsCodeVisionTest" => ("rust.inheritors", false),
        "RsReferenceCodeVisionTest" => ("rust.references", true),
        "RsVcsCodeVisionTestCase" => (crate::harness::VCS_CODE_VISION_PROVIDER_ID, false),
        other => {
            return Err(Unsupported::new(format!(
                "no code vision driver for `{other}`"
            )));
        }
    };
    CodeVisionTestCase::new()
        .with_config(ctx.config.clone())
        .test_wrapping(TestWrapping::None)
        .named(&ctx.method.name)
        .slow_usages(slow_usages)
        .test_providers(&trim_indent(ctx.call.string(0)?), "main.rs", &[group_id]);
    Ok(())
}

/// `RsTodoTest.doTest(text)`: `testTodos(text)` of a `.rs` file.
pub(super) fn todo_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    TodoItemsTestCase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .test_todos(ctx.call.string(0)?, "rs");
    Ok(())
}

/// `RsParameterInfoHandlerTestBase.checkByText` in its `(code, hint, index)` and
/// `(code, *hintWithIndex)` forms, and `RsGenericParameterInfoHandlerTest.checkByText(code,
/// hint, where, index)`.
pub(super) fn parameter_info_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let handler = ctx
        .file
        .base_class_args
        .iter()
        .find_map(|arg| match arg {
            Arg::Call { callee, .. } => ParameterInfoHandlerKind::from_class(callee),
            _ => None,
        })
        .ok_or_else(|| {
            Unsupported::new(format!(
                "no parameter info handler in {:?}",
                ctx.file.base_class_args
            ))
        })?;
    let index = |arg: &Arg| match arg {
        Arg::Literal { value } => value
            .as_i64()
            .ok_or_else(|| Unsupported::new(format!("bad parameter index {value}"))),
        other => Err(Unsupported::new(format!("bad parameter index {other:?}"))),
    };
    let code = call.string(0)?;
    let args = call.positional();
    let hints: Vec<(&str, i64)> =
        if call.defined_in.as_deref() == Some("RsGenericParameterInfoHandlerTest") {
            let hint = call.string(1)?;
            let where_ = call.string(2)?;
            let index = index(
                args.get(3)
                    .ok_or_else(|| Unsupported::new("`checkByText` without an index"))?,
            )?;
            if where_.is_empty() {
                vec![(hint, index)]
            } else {
                vec![(hint, index), (where_, 0)]
            }
        } else if let [_, Arg::String { value }, last] = args.as_slice() {
            vec![(value.as_str(), index(last)?)]
        } else {
            args[1..]
                .iter()
                .map(|arg| match arg {
                    Arg::Pair { first, second } => Ok((
                        first
                            .as_str()
                            .ok_or_else(|| Unsupported::new(format!("bad hint {first:?}")))?,
                        index(second)?,
                    )),
                    other => Err(Unsupported::new(format!("bad hint {other:?}"))),
                })
                .collect::<Result<_, _>>()?
        };
    RsParameterInfoHandlerTestBase::new(handler)
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .check_by_text(code, &hints);
    Ok(())
}
