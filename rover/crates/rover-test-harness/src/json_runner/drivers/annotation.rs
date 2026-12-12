//! Drivers of the annotator, inspection, quick fix, copy-paste and auto-import test bases.

use rover_base::experiments::RsExperiments;

use crate::harness::{
    AutoImportFixTestBase, HighlightFlags, RsAddImportOnCopyPasteTestBase, RsAnnotationTestBase,
    RsConvertJsonToStructCopyPasteTestBase,
};
use crate::json_runner::{Arg, Call, CorpusFile, DriverContext, Unsupported};
use crate::util::{prepend_indent, trim_indent};

fn highlight_flags(call: &Call, defaults: HighlightFlags) -> HighlightFlags {
    HighlightFlags {
        check_warn: call.named_bool("checkWarn").unwrap_or(defaults.check_warn),
        check_info: call.named_bool("checkInfo").unwrap_or(defaults.check_info),
        check_weak_warn: call
            .named_bool("checkWeakWarn")
            .unwrap_or(defaults.check_weak_warn),
        ignore_extra_highlighting: call
            .named_bool("ignoreExtraHighlighting")
            .unwrap_or(defaults.ignore_extra_highlighting),
    }
}

/// The inspection of intermediate test bases that pass it to `RsInspectionsTestBase` themselves.
const INSPECTIONS_OF_BASES: &[(&str, &str)] = &[
    ("AutoImportFixTestBase", "RsUnresolvedReferenceInspection"),
    (
        "ConvertToTyUsingTraitMethodFixTestBase",
        "RsTypeCheckInspection",
    ),
    ("RsSSRTestBase", "SSBasedInspection"),
];

/// The annotator and inspection classes of an overridden `createAnnotationFixture`, e.g.
/// `RsAnnotationTestFixture(this, myFixture, annotatorClasses = listOf(A::class, B::class))`.
fn custom_annotation_fixture_classes(file: &CorpusFile) -> Option<Vec<String>> {
    let helper = file
        .helpers
        .iter()
        .find(|it| it.contains("fun createAnnotationFixture"))?;
    let class = regex::Regex::new(r"(\w+)::class").expect("invariant: a valid regex");
    Some(
        class
            .captures_iter(helper)
            .map(|it| it[1].to_owned())
            .collect(),
    )
}

/// The annotation test base of the class: its annotators or its inspection.
pub fn annotation_base(ctx: &DriverContext<'_>) -> RsAnnotationTestBase {
    let mut symbols: Vec<String> = ctx
        .file
        .base_class_symbols()
        .into_iter()
        .map(str::to_owned)
        .collect();
    if symbols.is_empty() {
        if let Some(classes) = custom_annotation_fixture_classes(ctx.file) {
            symbols = classes;
        } else if let Some((_, inspection)) = INSPECTIONS_OF_BASES
            .iter()
            .find(|(base, _)| ctx.file.class_chain().any(|it| it == *base))
        {
            symbols.push((*inspection).to_owned());
        }
    }
    let symbols: Vec<&str> = symbols.iter().map(String::as_str).collect();
    let is_inspection = ctx
        .file
        .base_classes
        .iter()
        .any(|it| it == "RsInspectionsTestBase");
    let mut base = if is_inspection {
        RsAnnotationTestBase::with_inspection(symbols.first().copied().unwrap_or_default())
    } else {
        RsAnnotationTestBase::with_annotators(&symbols)
    };
    if ctx
        .file
        .helpers
        .iter()
        .any(|it| it.contains("registerSeverities"))
    {
        base = base.register_color_severities();
    }
    base.with_config(ctx.config.clone()).named(&ctx.method.name)
}

pub(super) fn annotation_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = annotation_base(ctx);
    match call.callee.as_str() {
        "checkByText" => base.check_by_text_with(
            call.string(0)?,
            highlight_flags(call, HighlightFlags::default()),
        ),
        "checkByCodeFragment" => {
            let constructor = call
                .code(2)?
                .strip_prefix("::")
                .ok_or_else(|| Unsupported::new("the fragment constructor is not a reference"))?;
            base.check_by_code_fragment(
                call.string(0)?,
                call.string(1)?,
                constructor,
                highlight_flags(call, HighlightFlags::default()),
            )
        }
        "checkErrors" => base.check_errors(call.string(0)?),
        "checkWarnings" => base.check_warnings(call.string(0)?),
        "checkInfo" => base.check_info(call.string(0)?),
        "checkHighlighting" => base.check_by_text_with(
            call.string(0)?,
            HighlightFlags {
                ignore_extra_highlighting: call
                    .positional()
                    .get(1)
                    .and_then(|it| it.as_bool())
                    .or_else(|| call.named_bool("ignoreExtraHighlighting"))
                    .unwrap_or(true),
                ..HighlightFlags::ERRORS
            },
        ),
        "checkByFileTree" => base.check_by_file_tree(
            call.string(0)?,
            highlight_flags(call, HighlightFlags::default()),
            call.named_bool("stubOnly").unwrap_or(true),
        ),
        "checkFixByText" => base.check_fix_by_text_with(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
            highlight_flags(call, HighlightFlags::default()),
        ),
        "checkFixByTextWithLiveTemplate" => {
            let file_name = call
                .named("fileName")
                .or_else(|| call.positional().get(4).copied());
            if file_name.is_some_and(|it| it.as_str() != Some("main.rs"))
                || call.positional().len() > 5
            {
                return Err(Unsupported::new(
                    "`checkFixByTextWithLiveTemplate` with a file name or positional flags",
                ));
            }
            base.check_fix_by_text_with_live_template(
                call.string(0)?,
                call.string(1)?,
                call.string(2)?,
                call.string(3)?,
                highlight_flags(call, HighlightFlags::default()),
            )
        }
        "checkFixByTextWithoutHighlighting" => base.check_fix_by_text_without_highlighting(
            call.string(0)?,
            call.string(1)?,
            call.string(2)?,
        ),
        "checkFixByFileTree" => {
            let flag = |index: usize, name: &str, default: bool| match call
                .named(name)
                .or_else(|| call.positional().get(index).copied())
            {
                Some(arg) => arg.as_bool().ok_or_else(|| {
                    Unsupported::new(format!("`checkFixByFileTree` has a non-literal `{name}`"))
                }),
                None => Ok(default),
            };
            let flags = HighlightFlags {
                check_warn: flag(3, "checkWarn", true)?,
                check_info: flag(4, "checkInfo", false)?,
                check_weak_warn: flag(5, "checkWeakWarn", false)?,
                ..HighlightFlags::default()
            };
            base.check_fix_by_file_tree(
                call.string(0)?,
                call.string(1)?,
                call.string(2)?,
                flags,
                flag(6, "stubOnly", true)?,
            )
        }
        "checkFixByFileTreeWithoutHighlighting" => base
            .check_fix_by_file_tree_without_highlighting(
                call.string(0)?,
                call.string(1)?,
                call.string(2)?,
            ),
        "checkFixIsUnavailable" => base.check_fix_is_unavailable_with(
            call.string(0)?,
            call.string(1)?,
            highlight_flags(call, HighlightFlags::default()),
        ),
        "checkFixIsUnavailableByFileTree" => base.check_fix_is_unavailable_by_file_tree(
            call.string(0)?,
            call.string(1)?,
            highlight_flags(call, HighlightFlags::default()),
            call.named_bool("stubOnly").unwrap_or(true),
        ),
        "checkFixAvailableInSelectionOnly" => base.check_fix_available_in_selection_only(
            call.string(0)?,
            call.string(1)?,
            highlight_flags(call, HighlightFlags::default()),
        ),
        "checkDontTouchAstInOtherFiles" => {
            let arg = |name: &str, index: usize| {
                call.named(name)
                    .or_else(|| call.positional().get(index).copied())
            };
            let non_literal =
                |name: &str, arg: &Arg| Unsupported::new(format!("non-literal `{name}`: {arg:?}"));
            let check_info = arg("checkInfo", 1)
                .map(|it| it.as_bool().ok_or_else(|| non_literal("checkInfo", it)))
                .transpose()?
                .unwrap_or(false);
            let file_path = arg("filePath", 2)
                .map(|it| it.as_str().ok_or_else(|| non_literal("filePath", it)))
                .transpose()?;
            base.check_dont_touch_ast_in_other_files(call.string(0)?, check_info, file_path)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no annotation driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RemoveDbgFixesTest`: `checkFixByText(before, after)` checks the "Remove dbg!" fix by file
/// tree without highlighting, `checkFixIsUnavailable(text)` checks that the fix is unavailable.
pub(super) fn remove_dbg_fixes_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    const FIX_NAME: &str = "Remove dbg!";
    let call = ctx.call;
    let base = annotation_base(ctx);
    match call.callee.as_str() {
        "checkFixByText" => base.check_fix_by_file_tree_without_highlighting(
            FIX_NAME,
            call.string(0)?,
            call.string(1)?,
        ),
        "checkFixIsUnavailable" => {
            base.check_fix_is_unavailable_with(FIX_NAME, call.string(0)?, HighlightFlags::default())
        }
        other => {
            return Err(Unsupported::new(format!(
                "no `RemoveDbgFixesTest` driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RsUnresolvedReferenceInspectionTest.checkByText(text, ignoreWithoutQuickFix)` and
/// `checkByFileTree(text, ignoreWithoutQuickFix)`, which set the inspection option around the
/// checks of the base class.
pub(super) fn unresolved_reference_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let Some(ignore_without_quick_fix) = call.positional().get(1).copied() else {
        return annotation_driver(ctx);
    };
    let ignore_without_quick_fix = ignore_without_quick_fix.as_bool().ok_or_else(|| {
        Unsupported::new(format!(
            "non-literal `ignoreWithoutQuickFix`: {ignore_without_quick_fix:?}"
        ))
    })?;
    let base = annotation_base(ctx).inspection_option(
        "RsUnresolvedReferenceInspection",
        "ignoreWithoutQuickFix",
        ignore_without_quick_fix.into(),
    );
    match call.callee.as_str() {
        "checkByText" => base.check_by_text(call.string(0)?),
        "checkByFileTree" => {
            base.check_by_file_tree(call.string(0)?, HighlightFlags::default(), true)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no unresolved reference driver for `{other}`"
            )));
        }
    }
    Ok(())
}

/// `RsReferenceImporterTest.doTest(before, after, enabled)` and `doTestNotChanged(code,
/// enabled)`, which is `doTest(code, code, enabled)`.
pub(super) fn reference_importer_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let (before, after, enabled_index) = match call.callee.as_str() {
        "doTest" => (call.string(0)?, call.string(1)?, 2),
        "doTestNotChanged" => (call.string(0)?, call.string(0)?, 1),
        other => {
            return Err(Unsupported::new(format!(
                "no `RsReferenceImporterTest` driver for `{other}`"
            )));
        }
    };
    let enabled = match call
        .named("enabled")
        .or_else(|| call.positional().get(enabled_index).copied())
    {
        Some(arg) => arg
            .as_bool()
            .ok_or_else(|| Unsupported::new(format!("non-literal `enabled`: {arg:?}")))?,
        None => true,
    };
    annotation_base(ctx).check_unambiguous_imports_on_the_fly(before, after, enabled);
    Ok(())
}

/// `RsDocHighlightingAnnotatorTest.checkHighlightingStrict`:
/// `annotationFixture.checkHighlighting(text, ignoreExtraHighlighting = false)`.
pub(super) fn highlighting_strict_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    annotation_base(ctx).check_by_text_with(ctx.call.string(0)?, HighlightFlags::ERRORS);
    Ok(())
}

/// `RsSSRTestBase.doTest`: with the `SSR` experiment enabled, registers a structural search
/// inspection for the Rust pattern (`StructuralSearchProfileActionProvider.createNewInspection`)
/// as a configuration of `SSBasedInspection`, then `checkWarnings`.
pub(super) fn ssr_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let configuration = serde_json::json!({
        "fileType": "Rust",
        "searchPattern": crate::util::trim_indent(call.string(1)?),
    });
    annotation_base(ctx)
        .experimental_feature(RsExperiments::SSR, true)
        .inspection_option(
            "SSBasedInspection",
            "configurations",
            serde_json::Value::Array(vec![configuration]),
        )
        .check_warnings(call.string(0)?);
    Ok(())
}

/// `RsNeedlessLifetimesInspectionTest.doTest`: `checkFixIsUnavailable` with only the text,
/// `checkFixByText` with before and after, both of the "Elide lifetimes" fix with weak warnings.
pub(super) fn needless_lifetimes_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    const FIX_NAME: &str = "Elide lifetimes";
    let call = ctx.call;
    let base = annotation_base(ctx);
    let flags = HighlightFlags {
        check_weak_warn: true,
        ..HighlightFlags::default()
    };
    match call.positional().len() {
        1 => base.check_fix_is_unavailable_with(FIX_NAME, call.string(0)?, flags),
        2 => base.check_fix_by_text_with(FIX_NAME, call.string(0)?, call.string(1)?, flags),
        n => {
            return Err(Unsupported::new(format!(
                "no `doTest` overload with {n} arguments"
            )));
        }
    }
    Ok(())
}

/// `RsWhileTrueLoopInspectionTest.checkFix(before, after)`: `checkFixByText` of the "Use `loop`"
/// fix with weak warnings.
pub(super) fn while_true_loop_fix_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    annotation_base(ctx).check_fix_by_text_with(
        "Use `loop`",
        call.string(0)?,
        call.string(1)?,
        HighlightFlags {
            check_weak_warn: true,
            ..HighlightFlags::default()
        },
    );
    Ok(())
}

/// `RsDuplicatedTraitMethodBindingInspectionTest.doTest`: `checkByText(code, checkWeakWarn = true)`.
pub(super) fn weak_warnings_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    annotation_base(ctx).check_by_text_with(
        ctx.call.string(0)?,
        HighlightFlags {
            check_weak_warn: true,
            ..HighlightFlags::default()
        },
    );
    Ok(())
}

/// `DoctestFixTest.doTest(fixName, before, after)`: the fix applies to code in a doctest of
/// `lib.rs`.
pub(super) fn doctest_fix_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    const TEMPLATE: &str = "\
//- lib.rs
/// Lorem ipsum documentali Rust epmaxle tragi. Funebar
/// illi _qutiden_ nekto __ulimami_.
///
/// ```
%s
/// ```
///
/// Nor amibal queto [tidi] oureteba.
///
/// [tidi]: https://www.example.com
struct Foo;";
    let call = ctx.call;
    let template = |text: &str| TEMPLATE.replace("%s", &prepend_indent(&trim_indent(text), "/// "));
    annotation_base(ctx).check_fix_by_file_tree(
        call.string(0)?,
        &template(call.string(1)?),
        &template(call.string(2)?),
        HighlightFlags {
            check_warn: false,
            check_info: false,
            check_weak_warn: false,
            ..HighlightFlags::default()
        },
        true,
    );
    Ok(())
}

/// `RsConvertJsonToStructCopyPasteTest.doCopyPasteTest(before, after, toPaste, hasSerde)` and
/// `doCopyPasteTestWithLiveTemplate(before, after, toPaste, toType, hasSerde)`.
pub(super) fn copy_paste_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = RsConvertJsonToStructCopyPasteTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    let with_live_template = call.callee == "doCopyPasteTestWithLiveTemplate";
    let positional = call.positional();
    let has_serde_index = if with_live_template { 4 } else { 3 };
    let has_serde = match call
        .named("hasSerde")
        .or_else(|| positional.get(has_serde_index).copied())
    {
        Some(arg) => arg.as_bool().ok_or_else(|| {
            Unsupported::new(format!("`{}` has a non-literal `hasSerde`", call.callee))
        })?,
        None => false,
    };
    let (before, after, to_paste) = (call.string(0)?, call.string(1)?, call.string(2)?);
    if with_live_template {
        let to_type = call.named("toType").and_then(Arg::as_str);
        let to_type = match to_type {
            Some(to_type) => to_type,
            None => call.string(3)?,
        };
        base.do_copy_paste_test_with_live_template(before, after, to_paste, to_type, has_serde);
    } else {
        base.do_copy_paste_test(before, after, to_paste, has_serde);
    }
    Ok(())
}

/// `RsAddImportOnCopyPasteTest.doCopyPasteTest(before, after)`.
pub(super) fn add_import_on_copy_paste_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    RsAddImportOnCopyPasteTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name)
        .do_copy_paste_test(call.string(0)?, call.string(1)?);
    Ok(())
}

/// The checks of `AutoImportFixTestBase`.
pub(super) fn auto_import_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let call = ctx.call;
    let base = AutoImportFixTestBase::new()
        .with_config(ctx.config.clone())
        .named(&ctx.method.name);
    let check_optimize_imports = || match call
        .named("checkOptimizeImports")
        .or_else(|| call.positional().get(2).copied())
    {
        Some(arg) => arg.as_bool().ok_or_else(|| {
            Unsupported::new(format!("non-literal `checkOptimizeImports`: {arg:?}"))
        }),
        None => Ok(true),
    };
    let strings = |index: usize| -> Result<Vec<&str>, Unsupported> {
        call.positional()
            .get(index)
            .and_then(|it| it.as_strings())
            .ok_or_else(|| Unsupported::new("the expected elements are not literal"))
    };
    match call.callee.as_str() {
        "checkAutoImportFixByText" => base.check_auto_import_fix_by_text(
            call.string(0)?,
            call.string(1)?,
            check_optimize_imports()?,
        ),
        "checkAutoImportFixIsUnavailable" => {
            base.check_auto_import_fix_is_unavailable(call.string(0)?)
        }
        "checkAutoImportFixIsUnavailableByFileTree" => {
            base.check_auto_import_fix_is_unavailable_by_file_tree(call.string(0)?)
        }
        "checkAutoImportFixByTextWithoutHighlighting" => base
            .check_auto_import_fix_by_text_without_highlighting(call.string(0)?, call.string(1)?),
        "checkAutoImportFixByFileTree" => base.check_auto_import_fix_by_file_tree(
            call.string(0)?,
            call.string(1)?,
            check_optimize_imports()?,
        ),
        "checkAutoImportFixByFileTreeWithoutHighlighting" => base
            .check_auto_import_fix_by_file_tree_without_highlighting(
                call.string(0)?,
                call.string(1)?,
            ),
        "checkAutoImportFixByTextWithMultipleChoice" => base
            .check_auto_import_fix_by_text_with_multiple_choice(
                call.string(0)?,
                &strings(1)?,
                call.string(2)?,
                call.string(3)?,
            ),
        "checkAutoImportFixByFileTreeWithMultipleChoice" => base
            .check_auto_import_fix_by_file_tree_with_multiple_choice(
                call.string(0)?,
                &strings(1)?,
                call.string(2)?,
                call.string(3)?,
            ),
        "checkAutoImportVariantsByText" => {
            base.check_auto_import_variants_by_text(call.string(0)?, &strings(1)?)
        }
        other => {
            return Err(Unsupported::new(format!(
                "no auto-import driver for `{other}`"
            )));
        }
    }
    Ok(())
}
