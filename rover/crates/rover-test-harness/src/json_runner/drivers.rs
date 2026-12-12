//! The drivers of the typed test bases, keyed by test base class and callee.

use std::panic::{self, AssertUnwindSafe};

use crate::corpus::take_recorded_panic;
use crate::hooks::HookError;

mod analysis;
mod annotation;
mod completion;
mod editing;
mod golden;
mod macros;
mod presentation;

use self::analysis::{
    adjustment_driver, control_flow_graph_driver, file_path_resolve_driver,
    index_type_inference_driver, liveness_driver, macro_graph_builder_driver,
    macro_graph_walker_driver, memory_categorization_driver, mir_dataflow_driver,
    multi_resolve_driver, needs_drop_driver, rainbow_driver, resolve_derive_traits_driver,
    resolve_driver, short_type_rendering_driver, ty_trait_object_region_driver,
    type_resolving_driver, typification_driver,
};
pub use self::annotation::annotation_base;
use self::annotation::{
    add_import_on_copy_paste_driver, annotation_driver, auto_import_driver, copy_paste_driver,
    doctest_fix_driver, highlighting_strict_driver, needless_lifetimes_driver,
    reference_importer_driver, remove_dbg_fixes_driver, ssr_driver, unresolved_reference_driver,
    weak_warnings_driver, while_true_loop_fix_driver,
};
pub use self::completion::completion_base;
use self::completion::{
    code_fragment_completion_driver, completion_driver, completion_in_dumb_mode_only_driver,
    completion_sorting_driver, console_completion_driver, console_folding_driver,
    fragment_specifier_completion_driver, lambda_expr_completion_driver,
    primitive_type_completion_driver,
};
use self::editing::{editing_driver, intention_driver, postfix_template_driver, rename_driver};
use self::golden::golden_driver;
use self::macros::{macro_expansion_driver, proc_macro_attribute_driver};
use self::presentation::{
    cargo_crate_doc_line_marker_driver, code_vision_driver, impls_line_marker_popup_driver,
    parameter_info_driver, presentation_driver, todo_driver,
};
use crate::json_runner::{CorpusRunner, DriverContext, Unsupported};

/// Registers the drivers of the typed test bases with `runner`.
pub(super) fn register_drivers(runner: &mut CorpusRunner) {
    for callee in [
        "checkByText",
        "checkErrors",
        "checkWarnings",
        "checkInfo",
        "checkHighlighting",
        "checkByFileTree",
        "checkFixByText",
        "checkFixByTextWithoutHighlighting",
        "checkFixByFileTree",
        "checkFixByFileTreeWithoutHighlighting",
        "checkFixIsUnavailable",
        "checkFixIsUnavailableByFileTree",
        "checkFixAvailableInSelectionOnly",
        "checkDontTouchAstInOtherFiles",
        "checkFixByTextWithLiveTemplate",
    ] {
        runner.register("RsAnnotationTestBase", callee, annotation_driver);
    }
    for callee in ["checkFixByText", "checkFixIsUnavailable"] {
        runner.register("RemoveDbgFixesTest", callee, remove_dbg_fixes_driver);
    }
    for callee in ["doTest", "doTestNotChanged"] {
        runner.register("RsReferenceImporterTest", callee, reference_importer_driver);
    }
    runner.register("RsSSRTestBase", "doTest", ssr_driver);
    runner.register("DoctestFixTest", "doTest", doctest_fix_driver);
    runner.register(
        "RsDocHighlightingAnnotatorTest",
        "checkHighlightingStrict",
        highlighting_strict_driver,
    );
    runner.register(
        "RsNeedlessLifetimesInspectionTest",
        "doTest",
        needless_lifetimes_driver,
    );
    runner.register(
        "RsWhileTrueLoopInspectionTest",
        "checkFix",
        while_true_loop_fix_driver,
    );
    runner.register(
        "RsDuplicatedTraitMethodBindingInspectionTest",
        "doTest",
        weak_warnings_driver,
    );
    for callee in ["checkByText", "checkByFileTree"] {
        runner.register(
            "RsUnresolvedReferenceInspectionTest",
            callee,
            unresolved_reference_driver,
        );
    }
    for callee in [
        "checkAutoImportFixByText",
        "checkAutoImportFixIsUnavailable",
        "checkAutoImportFixByFileTree",
        "checkAutoImportFixByFileTreeWithoutHighlighting",
        "checkAutoImportFixIsUnavailableByFileTree",
        "checkAutoImportFixByTextWithoutHighlighting",
        "checkAutoImportFixByTextWithMultipleChoice",
        "checkAutoImportFixByFileTreeWithMultipleChoice",
        "checkAutoImportVariantsByText",
    ] {
        runner.register("AutoImportFixTestBase", callee, auto_import_driver);
    }
    runner.register("RsResolveTestBase", "checkByCode", resolve_driver);
    runner.register("RsResolveTestBase", "stubOnlyResolve", resolve_driver);
    runner.register("RsResolveTestBase", "checkByCodeGeneric", resolve_driver);
    runner.register("RsIncludeMacroResolveTest", "checkResolve", resolve_driver);
    runner.register(
        "RsStdlibResolveTest",
        "resolveDeriveTraits",
        resolve_derive_traits_driver,
    );
    runner.register(
        "RsFilePathResolveTest",
        "checkResolve",
        file_path_resolve_driver,
    );
    runner.register("RsMultiResolveTest", "doTest", multi_resolve_driver);
    runner.register("RsTypificationTestBase", "testExpr", typification_driver);
    runner.register(
        "RsTypificationTestBase",
        "stubOnlyTypeInfer",
        typification_driver,
    );
    runner.register("RsTypeResolvingTest", "testType", type_resolving_driver);
    runner.register(
        "RsIndexTypeInferenceTest",
        "doTest",
        index_type_inference_driver,
    );
    runner.register(
        "RsShortTypeRenderingTest",
        "testShortTypeExpr",
        short_type_rendering_driver,
    );
    for callee in ["doCopyPasteTest", "doCopyPasteTestWithLiveTemplate"] {
        runner.register(
            "RsConvertJsonToStructCopyPasteTest",
            callee,
            copy_paste_driver,
        );
    }
    runner.register(
        "RsConvertJsonToStructCopyPasteToolchainTest",
        "doCopyPasteTest",
        crate::toolchain::convert_json_to_struct_copy_paste_driver,
    );
    runner.register(
        "RsAddImportOnCopyPasteTest",
        "doCopyPasteTest",
        add_import_on_copy_paste_driver,
    );
    runner.register("RsNeedsDropTest", "doTest", needs_drop_driver);
    runner.register("RsRainbowVisitorTest", "checkRainbow", rainbow_driver);
    runner.register(
        "RsTyTraitObjectRegionTest",
        "doTest",
        ty_trait_object_region_driver,
    );
    runner.register(
        "RsCompletionSortingTest",
        "doTest",
        completion_sorting_driver,
    );
    runner.register("RsAdjustmentTest", "testExpr", adjustment_driver);
    runner.register("RsAdjustmentTest", "testFieldShorthand", adjustment_driver);
    runner.register(
        "RsMemoryCategorizationTest",
        "testExpr",
        memory_categorization_driver,
    );
    runner.register("RsLivenessTest", "check", liveness_driver);
    runner.register(
        "RsControlFlowGraphTest",
        "testCFG",
        control_flow_graph_driver,
    );
    runner.register(
        "RsMacroGraphBuilderTest",
        "check",
        macro_graph_builder_driver,
    );
    runner.register("RsMacroGraphWalkerTest", "check", macro_graph_walker_driver);
    for callee in [
        "doAvailableTest",
        "doAvailableSymmetricTest",
        "doAvailableTestWithLiveTemplate",
        "doUnavailableTest",
        "doAvailableTestWithFileTreeComplete",
        "checkAvailableInSelectionOnly",
    ] {
        runner.register("RsIntentionTestBase", callee, intention_driver);
    }
    runner.register(
        "AddFmtStringArgumentIntentionTest",
        "doTest",
        intention_driver,
    );
    runner.register("ToggleFeatureIntentionTest", "doTest", intention_driver);
    runner.register(
        "AddImportForPatternIntentionTest",
        "checkAutoImportVariantsByText",
        intention_driver,
    );
    for callee in [
        "doSingleCompletion",
        "doSingleCompletionByFileTree",
        "doFirstCompletion",
        "checkNoCompletion",
        "checkNoCompletionByFileTree",
        "checkContainsCompletion",
        "checkContainsCompletionByFileTree",
        "checkNotContainsCompletion",
        "checkCompletion",
        "checkSingleCompletion",
        "checkContainsCompletionPrefixes",
        "doSingleCompletionWithLiveTemplate",
        "checkCompletionWithLiveTemplate",
    ] {
        runner.register("RsCompletionTestBase", callee, completion_driver);
    }
    for callee in ["checkContains", "checkNotContains"] {
        runner.register(
            "RsFragmentSpecifierCompletionTest",
            callee,
            fragment_specifier_completion_driver,
        );
    }
    runner.register(
        "RsImplForCompletionTest",
        "checkCompletionInDumbModeOnly",
        completion_in_dumb_mode_only_driver,
    );
    runner.register(
        "RsPrimitiveTypeCompletionTest",
        "doTest",
        primitive_type_completion_driver,
    );
    for callee in ["doTest", "doTestWithTemplate"] {
        runner.register(
            "RsLambdaExprCompletionTest",
            callee,
            lambda_expr_completion_driver,
        );
    }
    for callee in [
        "doSingleAttributeCompletion",
        "checkAttributeCompletionByFileTree",
    ] {
        runner.register("RsAttributeCompletionTestBase", callee, completion_driver);
    }
    for callee in ["checkContainsCompletion", "checkSingleCompletion"] {
        runner.register(
            "RsConsoleCompletionTestBase",
            callee,
            console_completion_driver,
        );
    }
    runner.register(
        "RsConsoleFoldingTestBase",
        "doFoldingTest",
        console_folding_driver,
    );
    for callee in ["checkContainsCompletion", "checkNotContainsCompletion"] {
        runner.register(
            "RsCodeFragmentCompletionTestBase",
            callee,
            code_fragment_completion_driver,
        );
    }
    runner.register("RsInlineTestBase", "doTest", editing_driver);
    runner.register("RsInlineTestBase", "doUnavailableTest", editing_driver);
    runner.register("RsInlineTestBase", "expectError", editing_driver);
    for callee in ["doTest", "doTestByFileTree", "doTestWithConflicts"] {
        runner.register("RenameTest", callee, rename_driver);
    }
    runner.register("RsInlineValueTest", "doTest", editing_driver);
    runner.register("RsInlineValueTest", "checkError", editing_driver);
    for callee in [
        "doTest",
        "doTestCreateFile",
        "doTestConflictsError",
        "doTestNoConflicts",
    ] {
        runner.register("RsMoveTopLevelItemsTestBase", callee, editing_driver);
    }
    runner.register("RsExtractFunctionTest", "doTest", editing_driver);
    runner.register("ImplementMembersHandlerTest", "doTest", editing_driver);
    runner.register("RsGenerateBaseTest", "doTest", editing_driver);
    runner.register("RsGenerateBaseTest", "doUnavailableTest", editing_driver);
    runner.register("RsJoinLinesHandlerTestBase", "doTest", editing_driver);
    runner.register("RsJoinLinesHandlerTestBase", "doTestRaw", editing_driver);
    runner.register("RsSurrounderTestBase", "doTest", editing_driver);
    runner.register(
        "RsSurrounderTestBase",
        "doTestNotApplicable",
        editing_driver,
    );
    for callee in ["doTest", "doTestWithLiveTemplate", "doTestNotApplicable"] {
        runner.register("RsPostfixTemplateTest", callee, postfix_template_driver);
    }
    runner.register("RsSmartEnterProcessorTest", "doTest", editing_driver);
    runner.register("RsTypingTestBase", "doTestByText", editing_driver);
    runner.register("RsTypingTestBase", "doTest", editing_driver);
    runner.register("RsRawLiteralHashesBalancerTest", "doTest", editing_driver);
    runner.register(
        "RsAngleBraceTypedHandlerTest",
        "doComplexTest",
        editing_driver,
    );
    runner.register(
        "RsAttributeParenthesisTypedHandlerTest",
        "doComplexTest",
        editing_driver,
    );
    runner.register(
        "RsEnterInStringLiteralHandlerTest",
        "doTest",
        editing_driver,
    );
    runner.register(
        "RsEnterInLineCommentHandlerTest",
        "doDoctestTestByText",
        editing_driver,
    );
    runner.register("RsBraceMatcherTest", "doTest", editing_driver);
    runner.register("RsBraceMatcherTest", "doMatch", editing_driver);
    runner.register("RsBraceMatcherTest", "noMatch", editing_driver);
    runner.register(
        "RsLineMarkerProviderTestBase",
        "doTestByText",
        editing_driver,
    );
    runner.register(
        "RsImplsLineMarkerProviderTest",
        "doPopupTest",
        impls_line_marker_popup_driver,
    );
    runner.register(
        "CargoExecutableRunLineMarkerContributorTest",
        "doTest",
        editing_driver,
    );
    runner.register(
        "CargoFeatureLineMarkerProviderTest",
        "doTest",
        editing_driver,
    );
    runner.register(
        "RsMethodLineSeparatorProviderTest",
        "doTest",
        editing_driver,
    );
    for callee in ["doTest", "doCustomUrlTest"] {
        runner.register(
            "CargoCrateDocLineMarkerProviderTest",
            callee,
            cargo_crate_doc_line_marker_driver,
        );
    }
    runner.register(
        "CargoTomlLineMarkerProviderTestBase",
        "doTestByText",
        editing_driver,
    );
    for callee in ["moveDown", "moveUp", "moveDownAndBackUp"] {
        runner.register("RsStatementUpDownMoverTestBase", callee, editing_driver);
    }
    runner.register("RsItemUpDownMoverTest", "doTest", editing_driver);
    runner.register("RsFormatterTestBase", "doTextTest", editing_driver);
    runner.register("RsFormatterTestBase", "doTest", editing_driver);
    runner.register("RsFormatterTestBase", "checkNotChanged", editing_driver);
    runner.register("RsQuickDocumentationTest", "doTest", presentation_driver);
    runner.register(
        "RsQuickDocumentationTest",
        "doTestRegex",
        presentation_driver,
    );
    runner.register(
        "RsCodeHighlightingInQuickDocumentationTest",
        "doTest",
        presentation_driver,
    );
    runner.register("RsQuickNavigationInfoTest", "doTest", presentation_driver);
    runner.register("RsQuickDefinitionTest", "doTest", presentation_driver);
    runner.register("RsRenderedDocumentationTest", "doTest", presentation_driver);
    runner.register("RsResolveLinkTest", "doTest", presentation_driver);
    runner.register("RsStdlibResolveLinkTest", "doTest", presentation_driver);
    for callee in ["doUrlTestByText", "doUrlTestByFileTree"] {
        runner.register("RsDocumentationProviderTest", callee, presentation_driver);
    }
    runner.register(
        "RsExternalDocUrlTest",
        "doCustomUrlTestByFileTree",
        presentation_driver,
    );
    runner.register("RsFoldingBuilderTest", "doTest", presentation_driver);
    for class in [
        "RsHighlightExitPointsHandlerFactoryTest",
        "RsHighlightAwaitHandlerFactoryTest",
    ] {
        runner.register(class, "doTest", presentation_driver);
    }
    runner.register("RsInlayTypeHintsTestBase", "checkByText", editing_driver);
    runner.register(
        "RsChainMethodTypeHintsProviderTest",
        "doTest",
        editing_driver,
    );
    runner.register(
        "RsInlayParameterHintsProviderTest",
        "checkByText",
        editing_driver,
    );
    runner.register(
        "RsParameterInfoHandlerTestBase",
        "checkByText",
        parameter_info_driver,
    );
    for class in [
        "RsImplementationsCodeVisionTest",
        "RsReferenceCodeVisionTest",
        "RsVcsCodeVisionTestCase",
    ] {
        runner.register(class, "doTest", code_vision_driver);
    }
    runner.register("RsTodoTest", "doTest", todo_driver);
    for callee in [
        "doTest",
        "checkSingleMacro",
        "checkSingleMacroByTree",
        "doErrorTest",
    ] {
        runner.register("RsMacroExpansionTestBase", callee, macro_expansion_driver);
    }
    runner.register("RsParsingTestCaseBase", "doTest", golden_driver);
    runner.register("RsParsingTestCaseBase", "checkFileParsed", golden_driver);
    runner.register("RsLexingTestCase", "doTest", golden_driver);
    runner.register("RsHighlightingLexingTestCase", "doTest", golden_driver);
    runner.register("RsEscapesLexerTestCase", "doTest", golden_driver);
    runner.register("MirBuildTest", "doTest", golden_driver);
    for class in ["MaybeUninitializedPlacesTest", "BorrowsTest"] {
        runner.register(class, "doTest", mir_dataflow_driver);
    }
    runner.register(
        "ProcMacroAttributeTest",
        "doTest",
        proc_macro_attribute_driver,
    );
    runner.register(
        "ProcMacroAttributeTest",
        "checkNotAProcMacroOwner",
        proc_macro_attribute_driver,
    );
    runner.register_non_literal("*", "expect", expect_driver);
    runner.register_non_literal(
        "RsAnnotationTestBase",
        "checkByCodeFragment",
        annotation_driver,
    );
    runner.register_non_literal(
        "RsWithToolchainAnnotationTestBase",
        "check",
        crate::toolchain::toolchain_annotation_driver,
    );
    for callee in ["doUnavailableTest", "doTestRename", "doTestChangeSignature"] {
        runner.register_non_literal(
            "RsSuggestedRefactoringTestBase",
            callee,
            crate::suggested_refactoring::suggested_refactoring_driver,
        );
    }
}

/// `expect<T> { ... }`: the calls of the lambda, all with drivers, fail.
fn expect_driver(ctx: &DriverContext<'_>) -> Result<(), Unsupported> {
    let exception = ctx
        .call
        .type_args
        .first()
        .map_or("Throwable", |it| it.rsplit('.').next().unwrap_or(it));
    let body = crate::kotlin_dsl::parse_lambda(ctx.call.code(0)?)?;
    let mut calls = Vec::with_capacity(body.len());
    for chain in &body {
        let [call] = chain.as_slice() else {
            return Err(Unsupported::new(format!(
                "unsupported statement in `expect`: {chain:?}"
            )));
        };
        let call = call.to_call()?;
        let driver = ctx
            .runner
            .find_driver(ctx.file, &call, true)
            .ok_or_else(|| {
                Unsupported::new(format!(
                    "no driver for `{}.{}`",
                    ctx.file.class, call.callee
                ))
            })?;
        calls.push((call, driver));
    }
    let result = panic::catch_unwind(AssertUnwindSafe(|| {
        for (call, driver) in &calls {
            driver(&DriverContext {
                runner: ctx.runner,
                file: ctx.file,
                method: ctx.method,
                call,
                config: ctx.config.clone(),
            })?;
        }
        Ok(())
    }));
    match result {
        Ok(Ok(())) => panic!("Expected exception `{exception}`"),
        Ok(Err(reason)) => Err(reason),
        Err(payload) if payload.is::<HookError>() => panic::resume_unwind(payload),
        Err(_) => {
            take_recorded_panic();
            Ok(())
        }
    }
}
