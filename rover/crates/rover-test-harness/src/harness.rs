//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/completion/RsAttributeCompletionTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/template/postfix/RsPostfixTemplateTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/console/RsConsoleCompletionTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/console/RsConsoleCompletionTestFixture.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/ide/console/RsConsoleFoldingTestBase.kt
//!
//! Typed test bases mirroring the high-volume intellij-rust `*TestBase` classes. Each base
//! carries an [`RsTestBase`] configuration (with the same builder methods) and provides the
//! check methods of its Kotlin counterpart, implemented on top of [`TestFixture`] and the
//! engine hooks.
//!
//! [`RsTestBase`]: crate::fixture::RsTestBase
//! [`TestFixture`]: crate::fixture::TestFixture

/// Generates a test base struct holding an [`RsTestBase`](crate::fixture::RsTestBase) and
/// forwarding its builder methods.
macro_rules! test_base {
    ($(#[$meta:meta])* $name:ident { $($field:ident : $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone)]
        pub struct $name {
            pub base: $crate::fixture::RsTestBase,
            $(pub $field: $ty,)*
        }

        impl $name {
            pub fn named(mut self, name: &str) -> Self { self.base = self.base.named(name); self }
            pub fn with_config(mut self, config: $crate::fixture::TestConfig) -> Self { self.base = self.base.with_config(config); self }
            pub fn descriptor(mut self, descriptor: $crate::descriptors::ProjectDescriptor) -> Self { self.base = self.base.descriptor(descriptor); self }
            pub fn edition(mut self, edition: rover_cargo::project::workspace::Edition) -> Self { self.base = self.base.edition(edition); self }
            pub fn both_editions(mut self) -> Self { self.base = self.base.both_editions(); self }
            pub fn cfg_options(mut self, options: &[&str]) -> Self { self.base = self.base.cfg_options(options); self }
            pub fn cargo_features(mut self, features: &[&str]) -> Self { self.base = self.base.cargo_features(features); self }
            pub fn experimental_feature(mut self, feature: &str, enabled: bool) -> Self { self.base = self.base.experimental_feature(feature, enabled); self }
            pub fn without_experimental_feature(mut self, feature: &str) -> Self { self.base = self.base.without_experimental_feature(feature); self }
            pub fn mock_rustc_version(mut self, version: &str) -> Self { self.base = self.base.mock_rustc_version(version); self }
            pub fn min_rustc_version(mut self, version: &str) -> Self { self.base = self.base.min_rustc_version(version); self }
            pub fn max_rustc_version(mut self, version: &str) -> Self { self.base = self.base.max_rustc_version(version); self }
            pub fn skip_test_wrapping(mut self) -> Self { self.base = self.base.skip_test_wrapping(); self }
            pub fn skip_test_wrappings(mut self, wrappings: &[$crate::test_wrapping::TestWrapping]) -> Self { self.base = self.base.skip_test_wrappings(wrappings); self }
            pub fn test_wrapping(mut self, wrapping: $crate::test_wrapping::TestWrapping) -> Self { self.base = self.base.test_wrapping(wrapping); self }
            pub fn with_dumb_mode(mut self) -> Self { self.base = self.base.with_dumb_mode(); self }
            pub fn dumb_mode(mut self, dumb: bool) -> Self { self.base = self.base.dumb_mode(dumb); self }
            pub fn with_excluded_path(mut self, path: &str) -> Self { self.base = self.base.with_excluded_path(path); self }
            pub fn with_excluded_path_only_methods(mut self, path: &str, only_methods: bool) -> Self { self.base = self.base.with_excluded_path_only_methods(path, only_methods); self }
            pub fn expand_macros(mut self, scope: $crate::hooks::MacroExpansionScope, cache: &str) -> Self { self.base = self.base.expand_macros(scope, cache); self }
            pub fn disabled_macro_expansion(mut self) -> Self { self.base = self.base.disabled_macro_expansion(); self }
            pub fn check_ast_not_loaded(mut self, forbidden: impl Fn(&rover_base::vfs::VfsPath) -> bool + Send + Sync + 'static) -> Self { self.base = self.base.check_ast_not_loaded(forbidden); self }
            pub fn check_testmark_hit(mut self, testmark: &'static rover_base::openapiext::Testmark) -> Self { self.base = self.base.check_testmark_hit(testmark); self }
            pub fn check_testmark_not_hit(mut self, testmark: &'static rover_base::openapiext::Testmark) -> Self { self.base = self.base.check_testmark_not_hit(testmark); self }
            pub fn enabled_inspections(mut self, inspections: &[&str]) -> Self { self.base = self.base.enabled_inspections(inspections); self }
            pub fn batch_mode(mut self) -> Self { self.base = self.base.batch_mode(); self }
            pub fn hooks(mut self, hooks: std::sync::Arc<dyn $crate::hooks::TestEngineHooks>) -> Self { self.base = self.base.hooks(hooks); self }

            /// Runs `body` in a fixture of this configuration.
            #[track_caller]
            pub fn run(&self, body: impl Fn(&mut $crate::fixture::TestFixture)) {
                self.base.run(body);
            }
        }
    };
}

mod annotation;
mod auto_import;
mod base;
mod cargo;
mod completion;
mod console;
mod copy_paste;
mod documentation;
mod formatting;
mod hints;
mod intention;
mod line_markers;
mod macros;
mod mir;
mod presentation;
mod refactoring;
mod resolve;
mod syntax;
mod types;
mod typing;

pub use self::annotation::{
    HighlightFlags, RsAnnotationTestBase, RsAnnotatorTestBase, RsInspectionsTestBase,
    annotation_to_marker,
};
pub use self::auto_import::AutoImportFixTestBase;
pub use self::base::{
    check_by_file, check_by_text, check_by_text_with_live_template, check_caret_move,
    check_editor_action, check_editor_action_in, perform_editor_action,
};
pub use self::cargo::{CargoTomlTestBase, RunConfigurationProducerTestBase};
pub use self::completion::{
    CODE_FRAGMENT_FILE_NAME, RsCodeFragmentCompletionTestBase, RsCompletionSortingTestBase,
    RsCompletionTestBase,
};
pub use self::console::{CONSOLE_FILE_NAME, RsConsoleCompletionTestBase, RsConsoleFoldingTestBase};
pub use self::copy_paste::{
    RsAddImportOnCopyPasteTestBase, RsConvertJsonToStructCopyPasteTestBase,
};
pub use self::documentation::{
    RsDocumentationTestBase, RsQuickDefinitionTestBase, RsResolveLinkTestBase,
    RsStdlibResolveLinkTestBase,
};
pub use self::formatting::RsFormatterTestBase;
pub use self::hints::{
    CodeVisionTestCase, RsInlayHintsTestBase, RsInlayParameterHintsTestBase,
    RsParameterInfoHandlerTestBase, VCS_CODE_VISION_PROVIDER_ID,
};
pub use self::intention::RsIntentionTestBase;
pub use self::line_markers::{
    CargoTomlLineMarkerProviderTestBase, RsLineMarkerProviderTestBase, expected_line_markers,
};
pub use self::macros::{
    ProcMacroAttributeTestBase, RsMacroExpansionTestBase, RsMacroGraphBuilderTestBase,
    RsMacroGraphWalkerTestBase, TestProcMacroAttribute, check_all_macro_expansions_in_file,
};
pub use self::mir::{MirBuildTestBase, MirDataflowTestBase, RsControlFlowGraphTestBase};
pub use self::presentation::{
    RsFoldingTestBase, RsHighlightUsagesTestBase, RsStructureViewTestBase, TodoItemsTestCase,
    print_structure,
};
pub use self::refactoring::{
    ExtractFunctionAnswers, ImplementMemberSelection, RsExtractFunctionTestBase,
    RsGenerateBaseTest, RsImplementMembersTestBase, RsInlineTestBase, RsInlineValueTestBase,
    RsMoveTopLevelItemsTestBase, RsRefactoringTestBase, RsRenameTestBase, StructMemberSelection,
};
pub(crate) use self::resolve::ResolveFile;
pub use self::resolve::{RsResolveTestBase, check_resolved_file};
pub use self::syntax::{RsLexerTestBase, RsParsingTestBase};
pub use self::types::{
    RsAdjustmentTestBase, RsLivenessTestBase, RsMemoryCategorizationTestBase, RsNeedsDropTestBase,
    RsShortTypeRenderingTestBase, RsTyTraitObjectRegionTestBase, RsTypificationTestBase,
};
pub use self::typing::{
    RsJoinLinesHandlerTestBase, RsPostfixTemplateTestBase, RsSmartEnterProcessorTestBase,
    RsStatementUpDownMoverTestBase, RsSurrounderTestBase, RsTypingTestBase,
};

#[cfg(test)]
mod tests;
