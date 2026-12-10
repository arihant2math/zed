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

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::{Arc, LazyLock};

use rover_base::colors::RsColor;
use rover_base::ids::FileId;
use rover_base::openapiext::{Testmark, TestmarkPred};
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProjectsService;
use rover_cargo::project::workspace::{Edition, FeatureState, Package, PackageOrigin};
use rover_core::import::ImportCandidate;
use rover_core::utils::evaluation::ThreeValuedLogic;
use rover_db::RoverDb;
use rover_ide::docs::with_external_documentation_base_url;
use rover_ide::framework::{
    AUTO_INSERT_SELECT_CHAR, Annotation, HighlightSeverity, InlayHintKind, RangeMarkerId,
    StructureViewElement,
};
use rover_ide::inspections::import::auto_import_fix::AutoImportFix;
use rover_ide::inspections::import::ui::{ImportItemUi, with_mock_import_item_ui};
use rover_ide::refactoring::inline_value::InlineValueMode;
use rover_ide::typing::paste::{Transferable, convert_json_with_serde_present};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::lexer::RsEscapesLexer;
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::ptr::NodeKey;
use rover_syntax::red::{Direction, SyntaxToken, TreeOrigin};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

use crate::descriptors::ProjectDescriptor;
use crate::file_tree::{FileTree, TestProject, file_tree, file_tree_from_text};
use crate::fixture::{RsTestBase, TestConfig, TestFixture};
use crate::golden::{
    GoldenCase, GoldenDir, check_escapes_lexer_golden, check_highlighting_lexer_golden,
    check_lexer_golden, check_parsing_golden, dirs, parse_test_file, print_rust_tokens,
    psi_class_name, psi_to_string,
};
use crate::hooks::{
    AdjustedElement, AdjustmentInfo, AdjustmentKind, CmtInfo, CompletionOutcome, CompletionVariant,
    ConsoleFold, DocLinkContext, HighlightRequest, HookError, HookResult, InspectionOption,
    ItemWithAttrs, LivenessAtPathExpr, LivenessElement, MacroExpansionScope, MirDataflowAnalysis,
    ParameterInfoHandlerKind, ProcMacroAttributeKind, RefactoringRequest, ResolveOutcome,
    ResolvedElement, TypeRenderMode, expect_hook,
};
use crate::markers::{
    FoldMarker, HighlightCheck, HighlightMarker, HighlightMarkup, HintMarker, INJECT_MARKER,
    InlayDumpEntry, InlayDumpStyle, dump_inlays, extract_carets, extract_folds, extract_hints,
    has_caret_marker, parse_highlighting, remove_inlays, render_folds, render_hints,
    replace_caret_marker, replace_highlighting_comments_with_xml_tags,
    replace_highlighting_xml_tags_with_rust_comments, replace_selection_marker,
};
use crate::test_wrapping::TestWrapping;
use crate::util::{
    assert_same_elements, assert_same_lines, equals_ignore_whitespaces, kotlin_lines,
    single_project, trim_indent, workspace_or_fail,
};

/// Generates a test base struct holding an [`RsTestBase`] and forwarding its builder methods.
macro_rules! test_base {
    ($(#[$meta:meta])* $name:ident { $($field:ident : $ty:ty),* $(,)? }) => {
        $(#[$meta])*
        #[derive(Debug, Clone)]
        pub struct $name {
            pub base: RsTestBase,
            $(pub $field: $ty,)*
        }

        impl $name {
            pub fn named(mut self, name: &str) -> Self { self.base = self.base.named(name); self }
            pub fn with_config(mut self, config: TestConfig) -> Self { self.base = self.base.with_config(config); self }
            pub fn descriptor(mut self, descriptor: ProjectDescriptor) -> Self { self.base = self.base.descriptor(descriptor); self }
            pub fn edition(mut self, edition: Edition) -> Self { self.base = self.base.edition(edition); self }
            pub fn both_editions(mut self) -> Self { self.base = self.base.both_editions(); self }
            pub fn cfg_options(mut self, options: &[&str]) -> Self { self.base = self.base.cfg_options(options); self }
            pub fn cargo_features(mut self, features: &[&str]) -> Self { self.base = self.base.cargo_features(features); self }
            pub fn experimental_feature(mut self, feature: &str, enabled: bool) -> Self { self.base = self.base.experimental_feature(feature, enabled); self }
            pub fn without_experimental_feature(mut self, feature: &str) -> Self { self.base = self.base.without_experimental_feature(feature); self }
            pub fn mock_rustc_version(mut self, version: &str) -> Self { self.base = self.base.mock_rustc_version(version); self }
            pub fn min_rustc_version(mut self, version: &str) -> Self { self.base = self.base.min_rustc_version(version); self }
            pub fn max_rustc_version(mut self, version: &str) -> Self { self.base = self.base.max_rustc_version(version); self }
            pub fn skip_test_wrapping(mut self) -> Self { self.base = self.base.skip_test_wrapping(); self }
            pub fn skip_test_wrappings(mut self, wrappings: &[TestWrapping]) -> Self { self.base = self.base.skip_test_wrappings(wrappings); self }
            pub fn test_wrapping(mut self, wrapping: TestWrapping) -> Self { self.base = self.base.test_wrapping(wrapping); self }
            pub fn with_dumb_mode(mut self) -> Self { self.base = self.base.with_dumb_mode(); self }
            pub fn dumb_mode(mut self, dumb: bool) -> Self { self.base = self.base.dumb_mode(dumb); self }
            pub fn with_excluded_path(mut self, path: &str) -> Self { self.base = self.base.with_excluded_path(path); self }
            pub fn with_excluded_path_only_methods(mut self, path: &str, only_methods: bool) -> Self { self.base = self.base.with_excluded_path_only_methods(path, only_methods); self }
            pub fn expand_macros(mut self, scope: MacroExpansionScope, cache: &str) -> Self { self.base = self.base.expand_macros(scope, cache); self }
            pub fn disabled_macro_expansion(mut self) -> Self { self.base = self.base.disabled_macro_expansion(); self }
            pub fn check_ast_not_loaded(mut self, forbidden: impl Fn(&VfsPath) -> bool + Send + Sync + 'static) -> Self { self.base = self.base.check_ast_not_loaded(forbidden); self }
            pub fn check_testmark_hit(mut self, testmark: &'static Testmark) -> Self { self.base = self.base.check_testmark_hit(testmark); self }
            pub fn check_testmark_not_hit(mut self, testmark: &'static Testmark) -> Self { self.base = self.base.check_testmark_not_hit(testmark); self }
            pub fn enabled_inspections(mut self, inspections: &[&str]) -> Self { self.base = self.base.enabled_inspections(inspections); self }
            pub fn batch_mode(mut self) -> Self { self.base = self.base.batch_mode(); self }
            pub fn hooks(mut self, hooks: std::sync::Arc<dyn crate::hooks::TestEngineHooks>) -> Self { self.base = self.base.hooks(hooks); self }

            /// Runs `body` in a fixture of this configuration.
            #[track_caller]
            pub fn run(&self, body: impl Fn(&mut TestFixture)) {
                self.base.run(body);
            }
        }
    };
}

/// `checkByText(before, after) { action }`: configures `before`, runs `action` and checks the
/// editor against `after`.
#[track_caller]
pub fn check_by_text(
    fixture: &mut TestFixture,
    before: &str,
    after: &str,
    file_name: &str,
    action: impl FnOnce(&mut TestFixture),
) {
    fixture.inline_file(before, file_name);
    action(fixture);
    fixture.unwrap_test_wrapping();
    fixture.check_result(&replace_caret_marker(after));
}

/// `checkByFile { action }`: configures the golden file `<name>.rs` of `data_path`, runs
/// `action` and checks the editor against `<name>_after.rs`, ignoring trailing whitespace.
#[track_caller]
pub fn check_by_file(
    fixture: &mut TestFixture,
    data_path: &str,
    test_name: &str,
    action: impl FnOnce(&mut TestFixture),
) {
    let case = GoldenDir::new(data_path).case(test_name);
    let after = GoldenDir::new(data_path).case(&format!("{}_after", case.name()));
    fixture.configure_by_text_named(&format!("{}.rs", case.name()), &case.load("rs"));
    action(fixture);
    fixture.check_result_stripping_trailing_spaces(&after.load("rs"));
}

/// `checkByTextWithLiveTemplate(before, after, toType) { action }`: like [`check_by_text`], but
/// `action` must start a live template, which typing `to_type` finishes.
#[track_caller]
pub fn check_by_text_with_live_template(
    fixture: &mut TestFixture,
    before: &str,
    after: &str,
    to_type: &str,
    file_name: &str,
    action: impl FnOnce(&mut TestFixture),
) {
    check_by_text(fixture, before, after, file_name, |fixture| {
        action(fixture);
        assert!(
            fixture.editor().template_state().is_some(),
            "no template is running after the action"
        );
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, to_type)));
        assert!(
            fixture.editor().template_state().is_none(),
            "the template is still running after typing {to_type:?}"
        );
    });
}

/// `checkCaretMove(code) { action }`: configures `code` with the caret at `/*caret_before*/`,
/// runs `action` and checks that the text is unchanged and the caret is at `/*caret_after*/`.
#[track_caller]
pub fn check_caret_move(base: &RsTestBase, code: &str, action: impl Fn(&mut TestFixture)) {
    base.run(|fixture| {
        fixture.inline_main(
            &code
                .replace("/*caret_before*/", "<caret>")
                .replace("/*caret_after*/", ""),
        );
        action(fixture);
        fixture.check_result(
            &code
                .replace("/*caret_after*/", "<caret>")
                .replace("/*caret_before*/", ""),
        );
    });
}

/// `myFixture.performEditorAction(actionId)`, a command the undo manager records; `$Undo` and
/// `$Redo` act on the undo history of the editor.
#[track_caller]
pub fn perform_editor_action(fixture: &mut TestFixture, action_id: &str) {
    match action_id {
        "$Undo" => fixture.undo(),
        "$Redo" => fixture.redo(),
        _ => {
            let hooks = fixture.hooks().clone();
            fixture.execute_command(None, |fixture| {
                fixture.with_editor(|db, editor| {
                    expect_hook(hooks.perform_editor_action(db, editor, action_id))
                })
            });
        }
    }
}

/// `checkEditorAction`: multi-file fixtures with `//-` are checked as directories.
#[track_caller]
pub fn check_editor_action(
    base: &RsTestBase,
    before: &str,
    after: &str,
    action_id: &str,
    trim: bool,
) {
    base.run(|fixture| check_editor_action_in(fixture, before, after, action_id, trim));
}

/// [`check_editor_action`] in an existing fixture, for tests checking several actions.
#[track_caller]
pub fn check_editor_action_in(
    fixture: &mut TestFixture,
    before: &str,
    after: &str,
    action_id: &str,
    trim: bool,
) {
    let trim_if_needed = |text: &str| {
        if trim {
            trim_indent(text)
        } else {
            text.to_owned()
        }
    };
    let perform = |fixture: &mut TestFixture| perform_editor_action(fixture, action_id);
    if before.contains("//-") {
        fixture.configure_by_file_tree(before);
        perform(fixture);
        fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
    } else {
        check_by_text(
            fixture,
            &trim_if_needed(before),
            &trim_if_needed(after),
            "main.rs",
            perform,
        );
    }
}

test_base!(
    /// `RsLexingTestCaseBase`: token dumps compared with `.txt` golden files.
    RsLexerTestBase { data_path: String }
);

impl Default for RsLexerTestBase {
    fn default() -> Self {
        RsLexerTestBase::new(dirs::LEXER)
    }
}

impl RsLexerTestBase {
    pub fn new(data_path: &str) -> RsLexerTestBase {
        RsLexerTestBase {
            base: RsTestBase::new(),
            data_path: data_path.to_owned(),
        }
    }

    /// `doTest()` of the test `test_name`.
    #[track_caller]
    pub fn do_test(&self, test_name: &str) {
        check_lexer_golden(&GoldenDir::new(&self.data_path).case(test_name));
    }

    /// `doTest(lexer)` of the test `test_name` with an escapes lexer.
    #[track_caller]
    pub fn do_escapes_test(&self, test_name: &str, lexer: RsEscapesLexer) {
        check_escapes_lexer_golden(&GoldenDir::new(&self.data_path).case(test_name), lexer);
    }

    /// `doTest()` of the test `test_name` with the highlighting lexer.
    #[track_caller]
    pub fn do_highlighting_test(&self, test_name: &str) {
        check_highlighting_lexer_golden(&GoldenDir::new(&self.data_path).case(test_name));
    }

    /// Compares the token dump of `text` with `expected`.
    #[track_caller]
    pub fn check_tokens(&self, text: &str, expected: &str) {
        assert_same_lines(expected.trim_end(), print_rust_tokens(text).trim_end());
    }
}

test_base!(
    /// `RsParsingTestCaseBase`: syntax tree dumps compared with `.txt` golden files.
    RsParsingTestBase { data_path: String }
);

impl RsParsingTestBase {
    /// `data_path` is `complete` or `partial`, below the parser fixtures.
    pub fn new(data_path: &str) -> RsParsingTestBase {
        RsParsingTestBase {
            base: RsTestBase::new(),
            data_path: format!("org/rust/lang/core/parser/fixtures/{data_path}"),
        }
    }

    pub fn case(&self, test_name: &str) -> GoldenCase {
        GoldenDir::new(&self.data_path).case(test_name)
    }

    /// `doTest(checkResult = true)`: returns whether the file has parse errors.
    #[track_caller]
    pub fn do_test(&self, test_name: &str) -> bool {
        check_parsing_golden(&self.case(test_name))
    }

    /// `RsCompleteParsingTestCase.doTest`: the tree matches and has no errors.
    #[track_caller]
    pub fn do_complete_test(&self, test_name: &str) {
        assert!(
            !self.do_test(test_name),
            "unexpected parse errors in {test_name}"
        );
    }

    /// `RsPartialParsingTestCase.doTest`: the tree matches and has errors.
    #[track_caller]
    pub fn do_partial_test(&self, test_name: &str) {
        assert!(
            self.do_test(test_name),
            "expected parse errors in {test_name}"
        );
    }

    /// `checkFileParsed`: parsing terminates.
    pub fn check_file_parsed(&self, test_name: &str) {
        let text = self.case(test_name).load("rs");
        parse_test_file(text.trim());
    }

    /// Compares the tree of `code` with `expected`.
    #[track_caller]
    pub fn check_tree(&self, code: &str, expected: &str) {
        let root = parse_test_file(code).syntax_node();
        assert_same_lines(expected.trim_end(), psi_to_string(&root).trim_end());
    }
}

test_base!(
    /// `RsResolveTestBase`.
    RsResolveTestBase {}
);

impl Default for RsResolveTestBase {
    fn default() -> Self {
        RsResolveTestBase::new()
    }
}

#[track_caller]
fn resolve_at(fixture: &TestFixture, offset: TextSize) -> ResolveOutcome {
    expect_hook(fixture.hooks().resolve_at(
        fixture.db(),
        fixture.file_id(),
        offset,
        fixture.config().follow_macro_expansions,
    ))
}

/// `PsiElement.checkedResolve`: the single resolve result.
#[track_caller]
fn checked_resolve(fixture: &TestFixture, offset: TextSize, prefix: &str) -> ResolvedElement {
    match resolve_at(fixture, offset) {
        ResolveOutcome::Resolved(element) => element,
        ResolveOutcome::NoReference => panic!("{prefix}element doesn't have reference"),
        ResolveOutcome::Unresolved => panic!("{prefix}Failed to resolve the reference"),
        ResolveOutcome::Ambiguous(variants) => panic!(
            "{prefix}Failed to resolve the reference, multiple variants:\n{}",
            variants
                .iter()
                .map(|it| it.text.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// `checkResolvedFile`: `...suffix` matches the end of the path, anything else is a path in
/// the project.
pub fn check_resolved_file(
    fixture: &TestFixture,
    actual: &VfsPath,
    expected: &str,
) -> Result<(), String> {
    if let Some(suffix) = expected.strip_prefix("...") {
        if !actual.as_str().ends_with(suffix) {
            return Err(format!(
                "Should resolve to {expected}, was {actual} instead"
            ));
        }
        return Ok(());
    }
    let expected_path = fixture.path(expected.trim_start_matches('/'));
    if fixture.vfs().find_file(&expected_path).is_none() {
        return Err(format!("Can't find `{expected}` file"));
    }
    if *actual != expected_path {
        return Err(format!(
            "Should resolve to {expected_path}, was {actual} instead"
        ));
    }
    Ok(())
}

/// The file of a resolved element that `resolveByFileTree` checks (its `resolveFileProducer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ResolveFile {
    /// `getActualResolveFile`: the directory itself, or the file of the element or of the macro
    /// call it is expanded from (`contextualFile`).
    Contextual,
    /// `containingFile.virtualFile`: the file the element is in.
    Containing,
}

impl ResolveFile {
    #[track_caller]
    pub(crate) fn of(self, fixture: &TestFixture, element: &ResolvedElement) -> VfsPath {
        match self {
            ResolveFile::Contextual => element.file.clone(),
            ResolveFile::Containing => {
                let key = element
                    .key
                    .unwrap_or_else(|| panic!("{} is a directory, not in a file", element.file));
                let file = key.tree_id.file_id().unwrap_or_else(|| {
                    panic!(
                        "Should resolve into a file, was {} in a macro expansion of {} instead",
                        element.text, element.file
                    )
                });
                fixture
                    .db()
                    .file_path(file)
                    .unwrap_or_else(|| panic!("no path for the file of {}", element.text))
            }
        }
    }
}

impl RsResolveTestBase {
    pub fn new() -> RsResolveTestBase {
        RsResolveTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `checkByCode(code)`: the reference at `//^` resolves to the named element at `//X`, or
    /// does not resolve with `//^ unresolved`.
    #[track_caller]
    pub fn check_by_code(&self, code: &str) {
        self.check_by_code_in(code, "main.rs");
    }

    #[track_caller]
    pub fn check_by_code_in(&self, code: &str, file_name: &str) {
        self.check_by_code_with(code, file_name, "RsNamedElement", |fixture, offset| {
            expect_hook(fixture.hooks().named_element_at(
                fixture.db(),
                fixture.file_id(),
                offset,
                fixture.config().follow_macro_expansions,
            ))
        });
    }

    /// `checkByCodeGeneric<T>(code, fileName)`: like [`RsResolveTestBase::check_by_code_in`],
    /// with the `//X` target being the element of the PSI class `target_class` there.
    #[track_caller]
    pub fn check_by_code_generic(&self, code: &str, target_class: &str, file_name: &str) {
        self.check_by_code_with(code, file_name, target_class, |fixture, offset| {
            expect_hook(fixture.hooks().element_of_class_at(
                fixture.db(),
                fixture.file_id(),
                offset,
                target_class,
                fixture.config().follow_macro_expansions,
            ))
        });
    }

    #[track_caller]
    fn check_by_code_with(
        &self,
        code: &str,
        file_name: &str,
        target_class: &str,
        find_target: impl Fn(&TestFixture, TextSize) -> Option<NodeKey>,
    ) {
        self.base.run(|fixture| {
            fixture.inline_file(code, file_name);
            let marker = fixture.find_marker("^");
            if marker.data == "unresolved" {
                let outcome = resolve_at(fixture, marker.offset);
                assert!(
                    matches!(
                        outcome,
                        ResolveOutcome::Unresolved
                            | ResolveOutcome::NoReference
                            | ResolveOutcome::Ambiguous(_)
                    ),
                    "reference should be unresolved, was resolved to {outcome:?}"
                );
                return;
            }
            let resolved = checked_resolve(fixture, marker.offset, "");
            let target_marker = fixture.find_marker("X");
            assert!(target_marker.data.is_empty(), "Did not expect marker data");
            let target = find_target(fixture, target_marker.offset)
                .unwrap_or_else(|| panic!("No {target_class} at the `//X` marker"));
            assert!(
                resolved.key == Some(target),
                "reference should resolve to {target:?}, was {resolved:?} instead"
            );
        });
    }

    /// `RsMultiResolveTest.doTest(code)`: the reference at `//^` multi-resolves to exactly two
    /// elements, and `isReferenceTo` holds for both.
    #[track_caller]
    pub fn check_multi_resolve(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_file(code, "main.rs");
            let marker = fixture.find_marker("^");
            assert!(marker.data.is_empty(), "Did not expect marker data");
            let reference = expect_hook(fixture.hooks().multi_resolve_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
                fixture.config().follow_macro_expansions,
            ))
            .expect("No reference element at the `^` marker");
            let variants = reference
                .variants
                .unwrap_or_else(|| panic!("Failed to get reference for `{}`", reference.text));
            let resolved: Vec<&str> = variants.iter().map(|it| it.element.text.as_str()).collect();
            assert!(variants.len() == 2, "Expected 2 variants, got {resolved:?}");
            for variant in &variants {
                assert!(
                    variant.is_reference_to,
                    "Incorrect `isReferenceTo` implementation for the reference of `{}`: \
                     not a reference to `{}`",
                    reference.text, variant.element.text,
                );
            }
        });
    }

    /// `stubOnlyResolve`: like [`RsResolveTestBase::resolve_by_file_tree`], failing if the
    /// syntax tree of any file but the one with the caret is loaded.
    #[track_caller]
    pub fn stub_only_resolve(&self, code: &str) {
        self.resolve_by_file_tree_with(code, true, ResolveFile::Contextual);
    }

    /// `stubOnlyResolve(code) { it.containingFile.virtualFile }`: like
    /// [`RsResolveTestBase::stub_only_resolve`], checking the file containing the resolved
    /// element instead of the file of its macro call.
    #[track_caller]
    pub fn stub_only_resolve_to_containing_file(&self, code: &str) {
        self.resolve_by_file_tree_with(code, true, ResolveFile::Containing);
    }

    /// `resolveByFileTree`: the reference at `//^ path` resolves into the file `path` (or one of
    /// `a.rs|b.rs`, or a path ending with `...suffix`).
    #[track_caller]
    pub fn resolve_by_file_tree(&self, code: &str) {
        self.resolve_by_file_tree_with(code, false, ResolveFile::Contextual);
    }

    /// `resolveByFileTree` of a tree built by a `FileTreeBuilder`.
    #[track_caller]
    pub fn resolve_by_tree(&self, tree: &FileTree) {
        self.resolve_by_tree_with(tree, false, ResolveFile::Contextual);
    }

    /// `stubOnlyResolve` of a tree built by a `FileTreeBuilder`.
    #[track_caller]
    pub fn stub_only_resolve_tree(&self, tree: &FileTree) {
        self.resolve_by_tree_with(tree, true, ResolveFile::Contextual);
    }

    #[track_caller]
    fn resolve_by_file_tree_with(&self, code: &str, stub_only: bool, resolve_file: ResolveFile) {
        self.resolve_by_tree_with(&file_tree_from_text(code), stub_only, resolve_file);
    }

    #[track_caller]
    fn resolve_by_tree_with(&self, tree: &FileTree, stub_only: bool, resolve_file: ResolveFile) {
        self.base.run(|fixture| {
            let project = fixture.create_and_open_file_with_caret_marker(tree);
            if stub_only {
                let caret_file = project.file_with_caret().to_owned();
                fixture.check_ast_not_loaded(move |path| !path.as_str().ends_with(&caret_file));
            }
            let marker = fixture.find_marker("^");
            if marker.data == "unresolved" {
                let outcome = resolve_at(fixture, marker.offset);
                if let ResolveOutcome::Resolved(element) = outcome {
                    fixture.allow_ast_loading();
                    panic!("Should not resolve to {}", element.text);
                }
                return;
            }
            let element = checked_resolve(fixture, marker.offset, "");
            let actual = resolve_file.of(fixture, &element);
            let expected: Vec<&str> = marker.data.split('|').collect();
            let results: Vec<Result<(), String>> = expected
                .iter()
                .map(|it| check_resolved_file(fixture, &actual, it))
                .collect();
            if let [Err(message)] = results.as_slice() {
                panic!("{message}");
            }
            assert!(
                results.iter().any(Result::is_ok),
                "Should resolve to any of {expected:?}, was {actual} instead"
            );
        });
    }
}

test_base!(
    /// `RsTypificationTestBase`.
    RsTypificationTestBase {}
);

impl Default for RsTypificationTestBase {
    fn default() -> Self {
        RsTypificationTestBase::new()
    }
}

impl RsTypificationTestBase {
    pub fn new() -> RsTypificationTestBase {
        RsTypificationTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `testExpr(code)`: the expression at `//^ type1 | type2` has one of the types, there
    /// are no inference errors and all expressions are typified.
    #[track_caller]
    pub fn test_expr(&self, code: &str) {
        self.test_expr_with(code, "", false);
    }

    #[track_caller]
    pub fn test_expr_with(&self, code: &str, description: &str, allow_errors: bool) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            check_typification(fixture, description, allow_errors);
        });
    }

    /// `stubOnlyTypeInfer`.
    #[track_caller]
    pub fn stub_only_type_infer(&self, code: &str) {
        self.stub_only_type_infer_with(code, "", false);
    }

    #[track_caller]
    pub fn stub_only_type_infer_with(&self, code: &str, description: &str, allow_errors: bool) {
        let tree = file_tree_from_text(code);
        self.base.run(|fixture| {
            let project = fixture.create_and_open_file_with_caret_marker(&tree);
            let caret_file = project.file_with_caret().to_owned();
            fixture.check_ast_not_loaded(move |path| !path.as_str().ends_with(&caret_file));
            check_typification(fixture, description, allow_errors);
        });
    }

    /// `RsTypeResolvingTest.testType`: the type reference at `//^ type` has the type, both as
    /// written and as reconstructed from its `pathPsiSubst` rendering.
    #[track_caller]
    pub fn test_type(&self, code: &str, mode: TypeRenderMode, normalize: bool) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let marker = fixture.find_marker("^");
            let hooks = fixture.hooks();
            let types = expect_hook(hooks.type_reference_types_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
                normalize,
                mode,
            ))
            .unwrap_or_else(|| panic!("No RsTypeReference at the `//^` marker"));
            let expected = marker.data.as_str();
            assert!(types.ty == expected, "{} != {expected}", types.ty);
            if let Some(reconstructed) = types.reconstructed {
                assert!(reconstructed == expected, "{reconstructed} != {expected}");
            }
        });
    }
}

test_base!(
    /// `RsShortTypeRenderingTest`.
    RsShortTypeRenderingTestBase {}
);

impl Default for RsShortTypeRenderingTestBase {
    fn default() -> Self {
        RsShortTypeRenderingTestBase::new()
    }
}

impl RsShortTypeRenderingTestBase {
    pub fn new() -> RsShortTypeRenderingTestBase {
        RsShortTypeRenderingTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `testShortTypeExpr(code)`: the `shortPresentableText` of the type of the expression at
    /// `//^ type` is `type`.
    #[track_caller]
    pub fn test_short_type_expr(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let marker = fixture.find_marker("^");
            let actual = expect_hook(fixture.hooks().expr_short_type_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
            ))
            .unwrap_or_else(|| panic!("No RsExpr at the `//^` marker"));
            assert_eq!(marker.data, actual);
        });
    }
}

test_base!(
    /// `RsNeedsDropTest`.
    RsNeedsDropTestBase {}
);

impl Default for RsNeedsDropTestBase {
    fn default() -> Self {
        RsNeedsDropTestBase::new()
    }
}

impl RsNeedsDropTestBase {
    pub fn new() -> RsNeedsDropTestBase {
        RsNeedsDropTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, beforeCode)`: whether the raw type of the type reference at
    /// `//^ needs_drop`, `//^ !needs_drop` or `//^ ?needs_drop` needs drop, with `Copy`, `Drop`
    /// and a `Droppable` struct implementing `Drop` declared between `before_code` and `code`.
    #[track_caller]
    pub fn do_test(&self, code: &str, before_code: &str) {
        let full_test_code = format!(
            "
            {before_code}

            #[lang = \"copy\"]   pub trait Copy {{}}
            #[lang = \"drop\"]   pub trait Drop {{}}

            struct Droppable;
            impl Drop for Droppable {{}}

            {code}
        "
        );
        self.base.run(|fixture| {
            fixture.inline_main(&full_test_code);
            let marker = fixture.find_marker("^");
            let expected = match marker.data.as_str() {
                "needs_drop" => ThreeValuedLogic::True,
                "!needs_drop" => ThreeValuedLogic::False,
                "?needs_drop" => ThreeValuedLogic::Unknown,
                data => panic!("Unknown marker: `{data}`"),
            };
            let hooks = fixture.hooks();
            let needs_drop = expect_hook(hooks.type_reference_needs_drop_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
            ))
            .unwrap_or_else(|| panic!("No RsTypeReference at the `//^` marker"));
            let message = match expected {
                ThreeValuedLogic::True => "Type needs drop",
                ThreeValuedLogic::False => "Type does not need drop",
                ThreeValuedLogic::Unknown => "Unknown if type needs drop",
            };
            assert!(expected == needs_drop, "{message} but was {needs_drop:?}");
        });
    }
}

test_base!(
    /// `RsTyTraitObjectRegionTest`.
    RsTyTraitObjectRegionTestBase {}
);

impl Default for RsTyTraitObjectRegionTestBase {
    fn default() -> Self {
        RsTyTraitObjectRegionTestBase::new()
    }
}

impl RsTyTraitObjectRegionTestBase {
    pub fn new() -> RsTyTraitObjectRegionTestBase {
        RsTyTraitObjectRegionTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code)`: the region of the first trait object in the raw type of the type
    /// reference at `//^ region` is `region`.
    #[track_caller]
    pub fn do_test(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let marker = fixture.find_marker("^");
            let hooks = fixture.hooks();
            let actual_region = expect_hook(hooks.type_reference_trait_object_region_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
            ))
            .unwrap_or_else(|| panic!("No RsTypeReference at the `//^` marker"))
            .unwrap_or_else(|| panic!("No TyTraitObject in the type at the `//^` marker"));
            let expected_region = marker.data.as_str();
            assert!(
                actual_region == expected_region,
                "{actual_region} != {expected_region}"
            );
        });
    }
}

test_base!(
    /// `RsCompletionSortingTest`.
    RsCompletionSortingTestBase {}
);

impl Default for RsCompletionSortingTestBase {
    fn default() -> Self {
        RsCompletionSortingTestBase::new()
    }
}

impl RsCompletionSortingTestBase {
    pub fn new() -> RsCompletionSortingTestBase {
        RsCompletionSortingTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, expected)`: basic completion at the caret shows exactly the `expected`
    /// items in this order, each given by the simple name of the class of its lookup object
    /// (the PSI element, or the `Int` index of a tuple field) and its lookup string.
    #[track_caller]
    pub fn do_test(&self, code: &str, expected: &[(&str, &str)]) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            assert!(
                has_caret_marker(code),
                "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
            );
            let hooks = fixture.hooks().clone();
            let outcome =
                fixture.with_editor(|db, editor| expect_hook(hooks.complete(db, editor, 1, true)));
            let CompletionOutcome::Lookup(elements) = outcome else {
                panic!("The only completion variant was inserted, no lookup elements to check");
            };
            assert!(
                elements.len() == expected.len(),
                "Wrong size of completion variants. Expected {}, actual: {}",
                expected.len(),
                elements.len()
            );
            for (actual, &(class, expected_name)) in elements.iter().zip(expected) {
                assert_eq!(expected_name, actual.lookup_string);
                assert!(
                    is_lookup_object_instance(actual, class),
                    "Expected a {class}, found {}",
                    lookup_object_class(actual)
                );
            }
        });
    }
}

/// Whether the lookup object of `variant` is an instance of the Kotlin class `class`, given by
/// its simple name.
fn is_lookup_object_instance(variant: &CompletionVariant, class: &str) -> bool {
    match variant.psi_element {
        Some(kind) => match class {
            "RsFieldDecl" => matches!(
                kind,
                SyntaxKind::NAMED_FIELD_DECL | SyntaxKind::TUPLE_FIELD_DECL
            ),
            _ => psi_class_name(kind).strip_suffix("Impl") == Some(class),
        },
        None => class == "Int" && variant.lookup_string.parse::<u32>().is_ok(),
    }
}

fn lookup_object_class(variant: &CompletionVariant) -> String {
    match variant.psi_element {
        Some(kind) => psi_class_name(kind),
        None if variant.lookup_string.parse::<u32>().is_ok() => "Int".to_owned(),
        None => "String".to_owned(),
    }
}

test_base!(
    /// `RsControlFlowGraphTest`: the control flow graph of the first function in the DOT
    /// language.
    RsControlFlowGraphTestBase {}
);

impl Default for RsControlFlowGraphTestBase {
    fn default() -> Self {
        RsControlFlowGraphTestBase::new()
    }
}

impl RsControlFlowGraphTestBase {
    pub fn new() -> RsControlFlowGraphTestBase {
        RsControlFlowGraphTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `testCFG(code, expected)`: a file without functions has nothing to check.
    #[track_caller]
    pub fn test_cfg(&self, code: &str, expected: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let hooks = fixture.hooks();
            let Some(dot) =
                expect_hook(hooks.control_flow_graph_dot(fixture.db(), fixture.file_id()))
            else {
                return;
            };
            let expected = trim_indent(expected);
            let actual = dot.trim_end();
            assert!(
                actual == expected,
                "expected:\n{expected}\nactual:\n{actual}"
            );
        });
    }
}

test_base!(
    /// `RsMacroGraphWalkerTest`: the fragment kinds `MacroGraphWalker` finds at the caret in the
    /// argument of a macro call.
    RsMacroGraphWalkerTestBase {}
);

impl Default for RsMacroGraphWalkerTestBase {
    fn default() -> Self {
        RsMacroGraphWalkerTestBase::new()
    }
}

impl RsMacroGraphWalkerTestBase {
    pub fn new() -> RsMacroGraphWalkerTestBase {
        RsMacroGraphWalkerTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `check(code, expected)`: the kinds (`FragmentKind` names) of the fragments found for
    /// the only macro call of `code` up to its caret are exactly `expected`.
    #[track_caller]
    pub fn check(&self, code: &str, expected: &[&str]) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let hooks = fixture.hooks();
            let actual: BTreeSet<String> = expect_hook(hooks.macro_graph_walker_fragment_kinds(
                fixture.db(),
                fixture.file_id(),
                fixture.caret_offset(),
            ))
            .into_iter()
            .collect();
            let expected: BTreeSet<String> = expected.iter().map(|it| (*it).to_owned()).collect();
            assert_eq!(expected, actual);
        });
    }
}

test_base!(
    /// `RsMacroGraphBuilderTest`: the depth-first traversal trace of the graph of a macro
    /// definition.
    RsMacroGraphBuilderTestBase {}
);

impl Default for RsMacroGraphBuilderTestBase {
    fn default() -> Self {
        RsMacroGraphBuilderTestBase::new()
    }
}

impl RsMacroGraphBuilderTestBase {
    pub fn new() -> RsMacroGraphBuilderTestBase {
        RsMacroGraphBuilderTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `check(code, expectedIndented)`: the depth-first traversal trace of the graph of the
    /// only macro definition of `code` is `expectedIndented.trimIndent()`.
    #[track_caller]
    pub fn check(&self, code: &str, expected_indented: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let hooks = fixture.hooks();
            let actual = expect_hook(hooks.macro_graph_trace(fixture.db(), fixture.file_id()));
            assert_eq!(trim_indent(expected_indented), actual);
        });
    }
}

#[track_caller]
fn check_typification(fixture: &TestFixture, description: &str, allow_errors: bool) {
    let marker = fixture.find_marker("^");
    let expected: Vec<&str> = marker.data.split('|').map(str::trim).collect();
    let hooks = fixture.hooks();
    let (db, file) = (fixture.db(), fixture.file_id());
    let follow_macro_expansions = fixture.config().follow_macro_expansions;
    let ty = expect_hook(hooks.expr_type_at(db, file, marker.offset, follow_macro_expansions))
        .expect("No expression at the `//^` marker");
    assert!(
        expected.contains(&ty.as_str()),
        "Type mismatch. Expected one of {expected:?}, found: {ty}. {description}"
    );
    if !allow_errors {
        let errors = expect_hook(hooks.inference_errors(db, file));
        assert!(
            errors.is_empty(),
            "Detected errors during type inference: \n{}",
            errors
                .iter()
                .map(|it| format!("\t{it}"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    let untypified = expect_hook(hooks.untypified_expressions(db, file));
    assert!(
        untypified.is_empty(),
        "Some expressions are not typified during type inference: \n{}\nNote: All `RsExpr`s must be typified during type inference",
        untypified
            .iter()
            .map(|it| format!("\tAt `{it}`"))
            .collect::<Vec<_>>()
            .join("\n")
    );
}

test_base!(
    /// `RsMacroExpansionTestBase`.
    RsMacroExpansionTestBase {}
);

impl Default for RsMacroExpansionTestBase {
    fn default() -> Self {
        RsMacroExpansionTestBase::new()
    }
}

impl RsMacroExpansionTestBase {
    pub fn new() -> RsMacroExpansionTestBase {
        RsMacroExpansionTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, *expectedExpansions)`: the macro calls of the file expand, in order, to
    /// the expected texts (ignoring whitespace), each hitting the testmark paired with it.
    #[track_caller]
    pub fn do_test(&self, code: &str, expected_expansions: &[(&str, Option<&'static Testmark>)]) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            check_all_macro_expansions_in_file(fixture, expected_expansions);
        });
    }

    /// `checkSingleMacro(code, expectedExpansion)`: the macro call at the `^` marker of the
    /// file expands to the expected text (ignoring whitespace).
    #[track_caller]
    pub fn check_single_macro(&self, code: &str, expected_expansion: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            check_single_macro_in_editor(fixture, expected_expansion);
        });
    }

    /// `checkSingleMacroByTree(code, expectedExpansion)`: like
    /// [`RsMacroExpansionTestBase::check_single_macro`] for a file tree opened at the file
    /// with the caret marker.
    #[track_caller]
    pub fn check_single_macro_by_tree(&self, code: &str, expected_expansion: &str) {
        self.base.run(|fixture| {
            fixture.create_and_open_file_with_caret_marker(&file_tree_from_text(code));
            check_single_macro_in_editor(fixture, expected_expansion);
        });
    }

    /// `doErrorTest(code)`: the expansion of the macro call at the `^` marker of the file
    /// fails.
    #[track_caller]
    pub fn do_error_test(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let range = macro_call_in_editor(fixture);
            let expansion = expect_hook(fixture.hooks().expand_macro_with_err(
                fixture.db(),
                fixture.file_id(),
                range,
            ));
            assert!(
                expansion.is_err(),
                "The macro call at the `^` marker expanded without errors:\n{}",
                fixture.file_text()
            );
        });
    }
}

/// `findElementInEditor<RsMacroCall>("^")`: the range of the macro call at the `^` marker.
#[track_caller]
fn macro_call_in_editor(fixture: &TestFixture) -> TextRange {
    let marker = fixture.find_marker("^");
    assert!(marker.data.is_empty(), "Did not expect marker data");
    let (db, file) = (fixture.db(), fixture.file_id());
    db.rust_syntax(file)
        .and_then(|root| root.token_at_offset(marker.offset).right_biased())
        .and_then(|token| {
            token
                .parent_ancestors()
                .find(|it| it.kind() == SyntaxKind::MACRO_CALL.raw())
        })
        .map(|call| call.text_range())
        .unwrap_or_else(|| panic!("No RsMacroCall at the `^` marker:\n{}", fixture.file_text()))
}

/// `findElementInEditor<RsMacroCall>("^")` followed by `checkMacroExpansion`.
#[track_caller]
fn check_single_macro_in_editor(fixture: &TestFixture, expected_expansion: &str) {
    let range = macro_call_in_editor(fixture);
    check_macro_expansion(
        fixture,
        range,
        expected_expansion,
        None,
        "Macro comparison failed",
    );
}

/// `RsMacroExpansionTestBase.checkAllMacroExpansionsInFile`: the macro calls of the open file
/// expand, in order, to the expected texts (ignoring whitespace), each hitting the testmark
/// paired with it.
#[track_caller]
pub fn check_all_macro_expansions_in_file(
    fixture: &TestFixture,
    expected_expansions: &[(&str, Option<&'static Testmark>)],
) {
    let hooks = fixture.hooks();
    let (db, file) = (fixture.db(), fixture.file_id());
    let calls = expect_hook(hooks.macro_calls(db, file));
    assert_eq!(
        calls.len(),
        expected_expansions.len(),
        "Number of macros calls is not equals to number of expected expansions: {} != {}",
        calls.len(),
        expected_expansions.len()
    );
    for (i, (&range, &(expected, mark))) in calls.iter().zip(expected_expansions).enumerate() {
        check_macro_expansion(
            fixture,
            range,
            expected,
            mark,
            &format!("{} macro comparison failed", i + 1),
        );
    }
}

/// `RsMacroExpansionTestBase.checkMacroExpansion`: the macro call at `range` of the open file
/// expands recursively to `expected` (ignoring whitespace), hitting `mark` if given.
#[track_caller]
fn check_macro_expansion(
    fixture: &TestFixture,
    range: TextRange,
    expected: &str,
    mark: Option<&'static Testmark>,
    error_message: &str,
) {
    let hooks = fixture.hooks();
    let (db, file) = (fixture.db(), fixture.file_id());
    let expand = || expect_hook(hooks.expand_macro_recursively(db, file, range));
    let expanded = match mark {
        Some(mark) => mark.check_hit(expand),
        None => expand(),
    };
    if !equals_ignore_whitespaces(expected, &expanded) {
        panic!(
            "{error_message}\nexpected:\n{}\nactual:\n{expanded}",
            trim_indent(expected)
        );
    }
}

test_base!(
    /// The checks of `RsAdjustmentTest`.
    RsAdjustmentTestBase {}
);

impl Default for RsAdjustmentTestBase {
    fn default() -> Self {
        RsAdjustmentTestBase::new()
    }
}

impl RsAdjustmentTestBase {
    pub fn new() -> RsAdjustmentTestBase {
        RsAdjustmentTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `testExpr(code)`: the expression at `//^ adj1, adj2` has exactly these adjustments.
    #[track_caller]
    pub fn test_expr(&self, code: &str) {
        self.check(code, AdjustedElement::Expr);
    }

    /// `testFieldShorthand(code)`: like [`RsAdjustmentTestBase::test_expr`] for the struct
    /// literal field at the marker.
    #[track_caller]
    pub fn test_field_shorthand(&self, code: &str) {
        self.check(code, AdjustedElement::StructLiteralField);
    }

    #[track_caller]
    fn check(&self, code: &str, element: AdjustedElement) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let marker = fixture.find_marker("^");
            let adjustments = expect_hook(fixture.hooks().adjustments_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
                element,
            ))
            .unwrap_or_else(|| panic!("No {element:?} at the `//^` marker"));
            let actual = adjustments
                .iter()
                .map(render_adjustment)
                .collect::<Vec<_>>()
                .join("\n");
            assert_eq!(marker.data.replace("), ", ")\n"), actual);
        });
    }
}

test_base!(
    /// The checks of `RsMemoryCategorizationTest`.
    RsMemoryCategorizationTestBase {}
);

impl Default for RsMemoryCategorizationTestBase {
    fn default() -> Self {
        RsMemoryCategorizationTestBase::new()
    }
}

impl RsMemoryCategorizationTestBase {
    pub fn new() -> RsMemoryCategorizationTestBase {
        RsMemoryCategorizationTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `testExpr(code, description)`: the expression at `//^ Category, MutabilityCategory`
    /// has this memory categorization.
    #[track_caller]
    pub fn test_expr(&self, code: &str, description: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let marker = fixture.find_marker("^");
            let cmt = expect_hook(fixture.hooks().expr_cmt_at(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
            ))
            .unwrap_or_else(|| panic!("No RsExpr at the `//^` marker"));
            let actual = render_cmt(cmt);
            assert!(
                actual == marker.data,
                "Category mismatch. Expected: {}, found: {actual}. {description}",
                marker.data
            );
        });
    }
}

test_base!(
    /// `RsLivenessTest`: the path expressions at the `//^` markers are exactly the last usages
    /// of the single binding of their function.
    RsLivenessTestBase {}
);

impl Default for RsLivenessTestBase {
    fn default() -> Self {
        RsLivenessTestBase::new()
    }
}

impl RsLivenessTestBase {
    pub fn new() -> RsLivenessTestBase {
        RsLivenessTestBase {
            base: RsTestBase::new(),
        }
    }

    #[track_caller]
    pub fn check(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let markers = fixture.find_markers("^");
            let at_markers: Vec<LivenessAtPathExpr> = markers
                .iter()
                .map(|marker| {
                    expect_hook(fixture.hooks().liveness_at_path_expr(
                        fixture.db(),
                        fixture.file_id(),
                        marker.offset,
                    ))
                    .unwrap_or_else(|| panic!("No RsPathExpr at the `//^ {}` marker", marker.data))
                })
                .collect();
            let first = at_markers.first().expect("No `//^` markers");
            let last_usages = first
                .last_usages
                .as_ref()
                .expect("The function has no liveness");
            let [last_usages] = last_usages.as_slice() else {
                panic!(
                    "Expected last usages of a single binding, got {}",
                    last_usages.len()
                );
            };

            let expected = distinct_elements(at_markers.iter().map(|it| &it.path_expr));
            let actual = distinct_elements(last_usages.iter());
            let identities = |elements: &[&LivenessElement]| {
                elements
                    .iter()
                    .map(|it| (it.range, it.kind))
                    .collect::<BTreeSet<_>>()
            };
            if identities(&expected) != identities(&actual) {
                let stmts_text = |elements: &[&LivenessElement]| {
                    elements
                        .iter()
                        .map(|it| {
                            it.expr_stmt_text.clone().unwrap_or_else(|| {
                                panic!("No RsExprStmt around the element at {:?}", it.range)
                            })
                        })
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                assert_eq!(stmts_text(&expected), stmts_text(&actual));
                let identities = |elements: &[&LivenessElement]| {
                    elements
                        .iter()
                        .map(|it| format!("{:?} at {:?}", it.kind, it.range))
                        .collect::<Vec<_>>()
                };
                panic!(
                    "expected last usages {:?}, actual {:?}",
                    identities(&expected),
                    identities(&actual)
                );
            }
        });
    }
}

/// The distinct elements in their first order, like `mapToSet`/`toSet`.
fn distinct_elements<'a>(
    elements: impl Iterator<Item = &'a LivenessElement>,
) -> Vec<&'a LivenessElement> {
    let mut seen = BTreeSet::new();
    elements
        .filter(|it| seen.insert((it.range, it.kind)))
        .collect()
}

/// `"${cmt?.category?.javaClass?.simpleName}, ${cmt?.mutabilityCategory}"`.
fn render_cmt(cmt: Option<CmtInfo>) -> String {
    let category = cmt
        .and_then(|it| it.category)
        .map_or_else(|| "null".to_owned(), |it| format!("{it:?}"));
    let mutability_category = cmt.map_or_else(
        || "null".to_owned(),
        |it| format!("{:?}", it.mutability_category),
    );
    format!("{category}, {mutability_category}")
}

fn render_adjustment(adjustment: &AdjustmentInfo) -> String {
    let name = match adjustment.kind {
        AdjustmentKind::NeverToAny => "neverToAny",
        AdjustmentKind::Deref => "deref",
        AdjustmentKind::OverloadedDeref => "overloaded_deref",
        AdjustmentKind::OverloadedDerefMut => "overloaded_deref_mut",
        AdjustmentKind::BorrowReference | AdjustmentKind::BorrowPointer => "borrow",
        AdjustmentKind::MutToConstPointer => "mutToConstPtr",
        AdjustmentKind::Unsize => "unsize",
        AdjustmentKind::ClosureFnPointer => "closureFnPointer",
        AdjustmentKind::ReifyFnPointer => "reifyFnPointer",
        AdjustmentKind::UnsafeFnPointer => "unsafeFnPointer",
    };
    format!("{name}({})", adjustment.target)
}

test_base!(
    /// `ProcMacroAttributeTest`: the procedural macro attribute detected on the only item with
    /// attributes.
    ProcMacroAttributeTestBase {}
);

/// `ProcMacroAttributeTest.TestProcMacroAttribute`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TestProcMacroAttribute {
    None,
    Derive,
    Attr { attr: String, index: usize },
}

impl std::fmt::Display for TestProcMacroAttribute {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            TestProcMacroAttribute::None => f.write_str("None"),
            TestProcMacroAttribute::Derive => f.write_str("Derive"),
            TestProcMacroAttribute::Attr { attr, index } => {
                write!(f, "Attr(attr={attr}, index={index})")
            }
        }
    }
}

impl Default for ProcMacroAttributeTestBase {
    fn default() -> Self {
        ProcMacroAttributeTestBase::new()
    }
}

impl ProcMacroAttributeTestBase {
    pub fn new() -> ProcMacroAttributeTestBase {
        ProcMacroAttributeTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, expectedAttr)`: the item is an `RsAttrProcMacroOwner` with the expected
    /// attribute, and a stub created for it keeps the text and offsets of the item.
    #[track_caller]
    pub fn do_test(&self, code: &str, expected: &TestProcMacroAttribute) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let item = find_item_with_attrs(fixture);
            let owner = item
                .proc_macro_owner
                .unwrap_or_else(|| panic!("{} must implement `RsAttrProcMacroOwner`", item.kind));
            let actual = match owner.attribute {
                None => TestProcMacroAttribute::None,
                Some(ProcMacroAttributeKind::Derive) => TestProcMacroAttribute::Derive,
                Some(ProcMacroAttributeKind::Attr { path, index }) => {
                    TestProcMacroAttribute::Attr { attr: path, index }
                }
            };
            assert!(
                actual == *expected,
                "expected: <{expected}> but was: <{actual}>"
            );
            if let (Some(stub), TestProcMacroAttribute::Attr { .. }) = (owner.stub, &actual) {
                assert_eq!(owner.item.stubbed_text, stub.stubbed_text);
                assert_eq!(owner.item.start_offset, stub.start_offset);
                assert_eq!(owner.item.end_of_attrs_offset, stub.end_of_attrs_offset);
            }
        });
    }

    /// `checkNotAProcMacroOwner(code)`: the item is not an `RsAttrProcMacroOwner`.
    #[track_caller]
    pub fn check_not_a_proc_macro_owner(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let item = find_item_with_attrs(fixture);
            assert!(
                item.proc_macro_owner.is_none(),
                "{} must NOT implement `RsAttrProcMacroOwner`",
                item.kind
            );
        });
    }
}

#[track_caller]
fn find_item_with_attrs(fixture: &TestFixture) -> ItemWithAttrs {
    expect_hook(
        fixture
            .hooks()
            .item_with_attrs(fixture.db(), fixture.file_id()),
    )
}

test_base!(
    /// `RsCompletionTestBase` with `RsCompletionTestFixture`.
    RsCompletionTestBase { file_name: String }
);

impl Default for RsCompletionTestBase {
    fn default() -> Self {
        RsCompletionTestBase::new()
    }
}

impl RsCompletionTestBase {
    pub fn new() -> RsCompletionTestBase {
        RsCompletionTestBase::with_file_name("main.rs")
    }

    pub fn with_file_name(file_name: &str) -> RsCompletionTestBase {
        RsCompletionTestBase {
            base: RsTestBase::new(),
            file_name: file_name.to_owned(),
        }
    }

    #[track_caller]
    fn prepare(&self, fixture: &mut TestFixture, code: &str) {
        if code.contains("//-") {
            fixture.configure_by_file_tree(code);
        } else {
            assert!(
                has_caret_marker(code),
                "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
            );
            fixture.inline_file(&trim_indent(code), &self.file_name);
        }
    }

    #[track_caller]
    fn complete(fixture: &mut TestFixture, auto_insert: bool) -> CompletionOutcome {
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| expect_hook(hooks.complete(db, editor, 1, auto_insert)))
    }

    #[track_caller]
    fn select(fixture: &mut TestFixture, lookup_string: &str, completion_char: char) {
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| {
            expect_hook(hooks.select_completion(db, editor, lookup_string, completion_char))
        });
    }

    /// `myFixture.completeBasic()`: the lookup strings, `None` when the single variant was
    /// inserted.
    #[track_caller]
    pub fn complete_basic(fixture: &mut TestFixture) -> Option<Vec<String>> {
        match Self::complete(fixture, true) {
            CompletionOutcome::Inserted => None,
            CompletionOutcome::Lookup(variants) => {
                Some(variants.into_iter().map(|it| it.lookup_string).collect())
            }
        }
    }

    /// `myFixture.completeBasic()`, then makes the first item whose presentable text is
    /// `presentable_text` the current lookup item and types `completion_char`.
    #[track_caller]
    pub fn complete_and_select_presentable(
        fixture: &mut TestFixture,
        presentable_text: &str,
        completion_char: char,
    ) {
        let variants = match Self::complete(fixture, true) {
            CompletionOutcome::Lookup(variants) => variants,
            CompletionOutcome::Inserted => {
                panic!("completion inserted its single variant instead of showing a lookup")
            }
        };
        let item = variants
            .iter()
            .find(|it| it.presentable_text == presentable_text)
            .unwrap_or_else(|| panic!("No `{presentable_text}` completion found"));
        Self::select(fixture, &item.lookup_string, completion_char);
    }

    /// `myFixture.completeBasicAllCarets(charToTypeAfterCompletion)`: basic completion at
    /// every caret, from the last one so that completions do not shift the carets still to
    /// complete; the lookup strings of all lookups.
    #[track_caller]
    pub fn complete_basic_all_carets(
        fixture: &mut TestFixture,
        char_to_type_after_completion: Option<char>,
    ) -> Vec<String> {
        let mut offsets = fixture.all_caret_offsets();
        fixture.remove_secondary_carets();
        offsets.reverse();
        let hooks = fixture.hooks().clone();
        let mut result = Vec::new();
        for offset in offsets {
            fixture.editor_mut().move_caret_to_offset(offset);
            let lookup_elements = Self::complete_basic(fixture);
            if let Some(c) = char_to_type_after_completion {
                fixture.with_editor(|db, editor| {
                    expect_hook(hooks.type_text(db, editor, c.encode_utf8(&mut [0; 4])))
                });
            }
            result.extend(lookup_elements.into_iter().flatten());
        }
        result
    }

    /// `executeSoloCompletion`. With several carets the completion runs at the primary caret,
    /// the last one, and its single item is inserted at every caret.
    #[track_caller]
    pub fn execute_solo_completion(fixture: &mut TestFixture) {
        let carets = fixture.all_caret_offsets();
        if carets.len() > 1 {
            Self::execute_solo_completion_at_carets(fixture, &carets);
            return;
        }
        match Self::complete(fixture, true) {
            CompletionOutcome::Inserted => {}
            CompletionOutcome::Lookup(variants) if variants.len() == 1 => {
                Self::select(fixture, &variants[0].lookup_string, '\n');
            }
            CompletionOutcome::Lookup(variants) => panic!(
                "Expected a single completion, but got {}\n{}",
                variants.len(),
                variants
                    .iter()
                    .map(|it| it.lookup_string.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            ),
        }
    }

    #[track_caller]
    fn execute_solo_completion_at_carets(fixture: &mut TestFixture, carets: &[TextSize]) {
        fixture.remove_secondary_carets();
        let (&primary, _) = carets.split_last().expect("invariant: several carets");
        fixture.editor_mut().move_caret_to_offset(primary);
        let variants = match Self::complete(fixture, false) {
            CompletionOutcome::Lookup(variants) => variants,
            CompletionOutcome::Inserted => unreachable!("completion without auto insertion"),
        };
        let [variant] = variants.as_slice() else {
            panic!(
                "Expected a single completion, but got {}\n{}",
                variants.len(),
                variants
                    .iter()
                    .map(|it| it.lookup_string.as_str())
                    .collect::<Vec<_>>()
                    .join("\n")
            );
        };
        let pending: Vec<RangeMarkerId> = carets
            .iter()
            .map(|&offset| {
                fixture
                    .editor_mut()
                    .create_range_marker(TextRange::empty(offset))
            })
            .collect();
        for (index, &marker) in pending.iter().enumerate().rev() {
            let editor = fixture.editor_mut();
            let offset = editor
                .marker_range(marker)
                .expect("caret markers survive completions at other carets")
                .start();
            editor.dispose_range_marker(marker);
            editor.move_caret_to_offset(offset);
            Self::select(fixture, &variant.lookup_string, AUTO_INSERT_SELECT_CHAR);
            if index > 0 {
                let caret = fixture.caret_offset();
                fixture.add_secondary_caret(caret);
            }
        }
    }

    /// `doSingleCompletion(before, after)`.
    #[track_caller]
    pub fn do_single_completion(&self, before: &str, after: &str) {
        assert!(has_caret_marker(after), "`after` must have a caret marker");
        self.base.run(|fixture| {
            self.prepare(fixture, before);
            Self::execute_solo_completion(fixture);
            fixture.unwrap_test_wrapping();
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    /// `doSingleCompletionWithLiveTemplate(before, toType, after)`: the single completion
    /// starts a template, which typing `to_type` finishes.
    #[track_caller]
    pub fn do_single_completion_with_live_template(
        &self,
        before: &str,
        to_type: &str,
        after: &str,
    ) {
        self.base.run(|fixture| {
            fixture.inline_file(&trim_indent(before), "main.rs");
            Self::execute_solo_completion(fixture);
            assert!(
                fixture.editor().template_state().is_some(),
                "no template is running after the completion"
            );
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, to_type)));
            assert!(
                fixture.editor().template_state().is_none(),
                "the template is still running after typing {to_type:?}"
            );
            fixture.unwrap_test_wrapping();
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    /// `checkCompletionWithLiveTemplate(lookupString, before, toType, after)`: selecting the
    /// item presented as `lookup_string` with `\n` starts a template, which typing `to_type`
    /// finishes.
    #[track_caller]
    pub fn check_completion_with_live_template(
        &self,
        lookup_string: &str,
        before: &str,
        to_type: &str,
        after: &str,
    ) {
        self.base.run(|fixture| {
            check_by_text_with_live_template(
                fixture,
                &trim_indent(before),
                &trim_indent(after),
                to_type,
                "main.rs",
                |fixture| Self::complete_and_select_presentable(fixture, lookup_string, '\n'),
            );
        });
    }

    /// `checkSingleCompletion(target, code)`: completes the only variant and checks that the
    /// text before the caret is `target`, either as a whole element or as adjacent leaves.
    #[track_caller]
    pub fn check_single_completion(&self, target: &str, code: &str) {
        self.base.run(|fixture| {
            assert!(
                has_caret_marker(code),
                "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
            );
            fixture.inline_file(&trim_indent(code), &self.file_name);
            Self::execute_solo_completion(fixture);

            let norm_name = substring_before_last(target, "()");
            let norm_name = substring_before_last(norm_name, " {}");
            let norm_name = substring_after_last(norm_name, "::");
            let norm_name = substring_after_last(norm_name, ".");
            let shift: u32 = if target.ends_with("()") || target.ends_with("::") {
                3
            } else if target.ends_with(" {}") {
                4
            } else {
                2
            };

            let text = fixture.file_text();
            let root = parse_file_with_origin(&text, TreeOrigin::synthetic()).syntax_node();
            let offset = fixture
                .caret_offset()
                .checked_sub(TextSize::from(shift))
                .expect("the caret is after the completed element");
            let element = root
                .token_at_offset(offset)
                .right_biased()
                .expect("an element at the caret");
            let skip_text_check = norm_name.is_empty() || norm_name.contains(' ');
            assert!(
                (skip_text_check || element.text() == norm_name)
                    && (fits_hierarchically(&element, target) || fits_linearly(&element, target)),
                "Wrong completion, expected `{target}`, but got\n{text}"
            );
        });
    }

    /// `RsAttributeCompletionTestBase.doSingleAttributeCompletion(before, after)`: completes
    /// the attribute as is and wrapped in `cfg_attr`.
    #[track_caller]
    pub fn do_single_attribute_completion(&self, before: &str, after: &str) {
        self.do_single_completion(before, after);
        self.do_single_completion(&with_cfg_attr(before), &with_cfg_attr(after));
    }

    /// `RsAttributeCompletionTestBase.checkAttributeCompletionByFileTree(variants, code)`.
    #[track_caller]
    pub fn check_attribute_completion_by_tree(&self, variants: &[&str], code: &str) {
        self.check_contains_completion_by_tree(variants, &file_tree_from_text(code));
        self.check_contains_completion_by_tree(
            variants,
            &file_tree_from_text(&with_cfg_attr(code)),
        );
    }

    /// `doSingleCompletionByFileTree(fileTree, after, forbidAstLoading)`.
    #[track_caller]
    pub fn do_single_completion_by_tree(
        &self,
        tree: &FileTree,
        after: &str,
        forbid_ast_loading: bool,
    ) {
        self.base.run(|fixture| {
            let project = fixture.create_and_open_file_with_caret_marker(tree);
            if forbid_ast_loading {
                let file_with_caret = project.file_with_caret().to_owned();
                fixture
                    .check_ast_not_loaded(move |path| !path.as_str().ends_with(&file_with_caret));
            }
            Self::execute_solo_completion(fixture);
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    /// `checkNoCompletionByFileTree` of a tree built by a `FileTreeBuilder`.
    #[track_caller]
    pub fn check_no_completion_by_tree(&self, tree: &FileTree) {
        self.base.run(|fixture| {
            let project = fixture.create_and_open_file_with_caret_marker(tree);
            let file_with_caret = project.file_with_caret().to_owned();
            fixture.check_ast_not_loaded(move |path| !path.as_str().ends_with(&file_with_caret));
            match Self::complete(fixture, true) {
                CompletionOutcome::Inserted => {
                    panic!("Expected zero completions, but one completion was auto inserted")
                }
                CompletionOutcome::Lookup(variants) => assert!(
                    variants.is_empty(),
                    "Expected zero completions, got {}.",
                    variants.len()
                ),
            }
        });
    }

    /// `checkContainsCompletionByFileTree` of a tree built by a `FileTreeBuilder`.
    #[track_caller]
    pub fn check_contains_completion_by_tree(&self, variants: &[&str], tree: &FileTree) {
        self.base.run(|fixture| {
            fixture.create_and_open_file_with_caret_marker(tree);
            let lookups = Self::lookup_strings(fixture, &format!("contain {variants:?}"));
            for variant in variants {
                assert!(
                    lookups.iter().any(|it| it == variant),
                    "Expected completions that contain {variant}, but got {lookups:?}"
                );
            }
        });
    }

    /// `doFirstCompletion(before, after)`.
    #[track_caller]
    pub fn do_first_completion(&self, before: &str, after: &str) {
        assert!(has_caret_marker(after), "`after` must have a caret marker");
        self.base.run(|fixture| {
            self.prepare(fixture, before);
            if let CompletionOutcome::Lookup(variants) = Self::complete(fixture, true)
                && let Some(first) = variants.first()
            {
                Self::select(fixture, &first.lookup_string, '\n');
            }
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    /// `checkCompletion(lookupString, before, after, completionChar)`.
    #[track_caller]
    pub fn check_completion(
        &self,
        lookup_string: &str,
        before: &str,
        after: &str,
        completion_char: char,
    ) {
        self.base.run(|fixture| {
            self.prepare(fixture, before);
            if let CompletionOutcome::Lookup(variants) = Self::complete(fixture, true) {
                assert!(
                    variants.iter().any(|it| it.lookup_string == lookup_string),
                    "Lookup string {lookup_string} not found"
                );
                Self::select(fixture, lookup_string, completion_char);
            }
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    /// `checkNoCompletion(code)`.
    #[track_caller]
    pub fn check_no_completion(&self, code: &str) {
        self.base.run(|fixture| {
            self.prepare(fixture, code);
            match Self::complete(fixture, true) {
                CompletionOutcome::Inserted => {
                    panic!("Expected zero completions, but one completion was auto inserted")
                }
                CompletionOutcome::Lookup(variants) => assert!(
                    variants.is_empty(),
                    "Expected zero completions, got {}.",
                    variants.len()
                ),
            }
        });
    }

    #[track_caller]
    fn lookup_strings(fixture: &mut TestFixture, what: &str) -> Vec<String> {
        match Self::complete(fixture, false) {
            CompletionOutcome::Lookup(variants) => {
                variants.into_iter().map(|it| it.lookup_string).collect()
            }
            CompletionOutcome::Inserted => {
                panic!("Expected completions that {what}, but got single variant")
            }
        }
    }

    /// `checkContainsCompletion(variants, code)`.
    #[track_caller]
    pub fn check_contains_completion(&self, variants: &[&str], code: &str) {
        self.base.run(|fixture| {
            self.prepare(fixture, code);
            let lookups = Self::lookup_strings(fixture, &format!("contain {variants:?}"));
            for variant in variants {
                assert!(
                    lookups.iter().any(|it| it == variant),
                    "Expected completions that contain {variant}, but got {lookups:?}"
                );
            }
        });
    }

    /// `checkNotContainsCompletion(variants, code)`.
    #[track_caller]
    pub fn check_not_contains_completion(&self, variants: &[&str], code: &str) {
        self.base.run(|fixture| {
            self.prepare(fixture, code);
            let lookups = Self::lookup_strings(fixture, &format!("don't contain {variants:?}"));
            assert!(
                !lookups.iter().any(|it| variants.contains(&it.as_str())),
                "Expected completions that don't contain {variants:?}, but got {lookups:?}"
            );
        });
    }

    /// `checkContainsCompletionPrefixes(prefixes, code)`.
    #[track_caller]
    pub fn check_contains_completion_prefixes(&self, prefixes: &[&str], code: &str) {
        self.base.run(|fixture| {
            self.prepare(fixture, code);
            let lookups = Self::lookup_strings(fixture, &format!("start with {prefixes:?}"));
            for prefix in prefixes {
                assert!(
                    lookups.iter().any(|it| it.starts_with(prefix)),
                    "Expected completions that start with {prefix}, but got {lookups:?}"
                );
            }
        });
    }
}

fn substring_before_last<'a>(text: &'a str, delimiter: &str) -> &'a str {
    text.rfind(delimiter).map_or(text, |index| &text[..index])
}

fn substring_after_last<'a>(text: &'a str, delimiter: &str) -> &'a str {
    text.rfind(delimiter)
        .map_or(text, |index| &text[index + delimiter.len()..])
}

/// Whether `token` or one of its ancestors has exactly the text `target`.
fn fits_hierarchically(token: &SyntaxToken, target: &str) -> bool {
    if token.text() == target {
        return true;
    }
    if token.text().len() > target.len() {
        return false;
    }
    for node in token.parent_ancestors() {
        let text = node.text();
        if text == target {
            return true;
        }
        if text.len() > target.len() {
            return false;
        }
    }
    false
}

/// Whether `token` together with the visible leaves to its left or to its right spells `target`.
fn fits_linearly(token: &SyntaxToken, target: &str) -> bool {
    check_linearly(token, target, Direction::Prev) || check_linearly(token, target, Direction::Next)
}

fn check_linearly(token: &SyntaxToken, target: &str, direction: Direction) -> bool {
    let mut leaf = token.clone();
    let mut text = String::new();
    while text.len() < target.len() {
        match direction {
            Direction::Prev => text.insert_str(0, leaf.text()),
            Direction::Next => text.push_str(leaf.text()),
        }
        if text == target {
            return true;
        }
        let next = match direction {
            Direction::Prev => prev_visible_leaf(&leaf),
            Direction::Next => next_visible_leaf(&leaf),
        };
        match next {
            Some(next) => leaf = next,
            None => break,
        }
    }
    false
}

/// `PsiTreeUtil.prevVisibleLeaf`: the previous leaf that is not empty or blank.
fn prev_visible_leaf(token: &SyntaxToken) -> Option<SyntaxToken> {
    std::iter::successors(token.prev_token(), SyntaxToken::prev_token)
        .find(|it| !it.text().trim().is_empty())
}

/// `PsiTreeUtil.nextVisibleLeaf`: the next leaf that is not empty or blank.
fn next_visible_leaf(token: &SyntaxToken) -> Option<SyntaxToken> {
    std::iter::successors(token.next_token(), SyntaxToken::next_token)
        .find(|it| !it.text().trim().is_empty())
}

/// Wraps the attribute holding the caret marker in `cfg_attr(unix, ...)`.
fn with_cfg_attr(code: &str) -> String {
    static ATTR_WITH_CARET: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(#!?)\[(.*/\*caret\*/.*)]").expect("invariant: a valid regex")
    });
    ATTR_WITH_CARET
        .replace_all(code, "${1}[cfg_attr(unix, ${2})]")
        .into_owned()
}

/// The name of the file of the console input, `RsConsoleView.VIRTUAL_FILE_NAME`.
pub const CONSOLE_FILE_NAME: &str = "IntellijRustRepl.rs";

test_base!(
    /// `RsConsoleCompletionTestBase` with `RsConsoleCompletionTestFixture`: completion in the
    /// input of the Rust console after the commands it executed.
    RsConsoleCompletionTestBase {}
);

impl Default for RsConsoleCompletionTestBase {
    fn default() -> Self {
        RsConsoleCompletionTestBase::new()
    }
}

impl RsConsoleCompletionTestBase {
    pub fn new() -> RsConsoleCompletionTestBase {
        RsConsoleCompletionTestBase {
            base: RsTestBase::new().descriptor(ProjectDescriptor::WithStdlib),
        }
    }

    /// `RsConsoleCompletionTestFixture.prepare(Before(previousCommands, lastCommand))`: an
    /// empty crate root and the console input; returns the previous commands, trimmed.
    #[track_caller]
    fn prepare(
        fixture: &mut TestFixture,
        previous_commands: &[&str],
        last_command: &str,
    ) -> Vec<String> {
        fixture.inline_file("", "main.rs");
        let last_command = trim_indent(last_command);
        assert!(
            has_caret_marker(&last_command),
            "Please, add `/*caret*/` or `<caret>` marker to\n{last_command}"
        );
        fixture.inline_file(&last_command, CONSOLE_FILE_NAME);
        previous_commands.iter().map(|it| trim_indent(it)).collect()
    }

    #[track_caller]
    fn complete(
        fixture: &mut TestFixture,
        previous_commands: &[String],
        auto_insert: bool,
    ) -> CompletionOutcome {
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| {
            expect_hook(hooks.complete_in_console(db, editor, previous_commands, 1, auto_insert))
        })
    }

    /// `RsConsoleCompletionTestFixture.checkContainsCompletion(Before(previousCommands,
    /// lastCommand), variants)`.
    #[track_caller]
    fn check_contains_completion_in(
        fixture: &mut TestFixture,
        previous_commands: &[&str],
        last_command: &str,
        variants: &[&str],
    ) {
        let previous_commands = Self::prepare(fixture, previous_commands, last_command);
        let lookups = match Self::complete(fixture, &previous_commands, false) {
            CompletionOutcome::Lookup(variants) => variants
                .into_iter()
                .map(|it| it.lookup_string)
                .collect::<Vec<_>>(),
            CompletionOutcome::Inserted => {
                panic!("Expected completions that contain {variants:?}, but no completions found")
            }
        };
        for variant in variants {
            assert!(
                lookups.iter().any(|it| it == variant),
                "Expected completions that contain {variant}, but got {lookups:?}"
            );
        }
    }

    /// `checkContainsCompletion(*commands, variants)`: the last command is the console input,
    /// the others were executed before. With a single previous command, also completes in
    /// both commands typed as one input, as is and inside `if true { }` and `fn main() { }`.
    #[track_caller]
    pub fn check_contains_completion(&self, commands: &[&str], variants: &[&str]) {
        let (last_command, previous_commands) = commands
            .split_last()
            .expect("`checkContainsCompletion` needs at least one command");
        self.base.run(|fixture| {
            Self::check_contains_completion_in(fixture, previous_commands, last_command, variants);
            if let [previous_command] = previous_commands {
                let all_commands = format!("{previous_command}{last_command}");
                for input in [
                    all_commands.clone(),
                    format!("if true {{ {all_commands} }}"),
                    format!("fn main() {{ {all_commands} }}"),
                ] {
                    Self::check_contains_completion_in(fixture, &[""], &input, variants);
                }
            }
        });
    }

    /// `checkSingleCompletion(previousCommands, lastCommandBefore, lastCommandAfter)`, the
    /// fixture's `doSingleCompletion`.
    #[track_caller]
    pub fn check_single_completion(
        &self,
        previous_commands: &str,
        last_command_before: &str,
        last_command_after: &str,
    ) {
        assert!(
            has_caret_marker(last_command_after),
            "`after` must have a caret marker"
        );
        self.base.run(|fixture| {
            let previous_commands =
                Self::prepare(fixture, &[previous_commands], last_command_before);
            match Self::complete(fixture, &previous_commands, true) {
                CompletionOutcome::Inserted => {}
                CompletionOutcome::Lookup(variants) if variants.len() == 1 => {
                    let hooks = fixture.hooks().clone();
                    fixture.with_editor(|db, editor| {
                        expect_hook(hooks.select_completion_in_console(
                            db,
                            editor,
                            &previous_commands,
                            &variants[0].lookup_string,
                            '\n',
                        ))
                    });
                }
                CompletionOutcome::Lookup(variants) => panic!(
                    "Expected a single completion, but got {}\n{}",
                    variants.len(),
                    variants
                        .iter()
                        .map(|it| it.lookup_string.as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                ),
            }
            fixture.check_result(&replace_caret_marker(&trim_indent(last_command_after)));
        });
    }
}

test_base!(
    /// `RsConsoleFoldingTestBase`: folding of backtraces printed to a Rust console.
    RsConsoleFoldingTestBase {}
);

impl Default for RsConsoleFoldingTestBase {
    fn default() -> Self {
        RsConsoleFoldingTestBase::new()
    }
}

impl RsConsoleFoldingTestBase {
    pub fn new() -> RsConsoleFoldingTestBase {
        RsConsoleFoldingTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doFoldingTest(tree, text)`: creates `tree`, prints `text` without its
    /// `//foldstart <placeholder>` and `//foldend` lines to the console and checks that the
    /// console folds exactly the lines between them.
    #[track_caller]
    pub fn do_folding_test(&self, tree: &str, text: &str) {
        let tree = file_tree_from_text(tree);
        let (input, expected_folds) = Self::create_console_fold_input(text);
        self.run(|fixture| {
            fixture.create_file_tree(&tree);
            let actual_folds = expect_hook(fixture.hooks().console_folds(fixture.db(), &input));
            assert_eq!(
                Self::render_text_with_folds(&input, &expected_folds),
                Self::render_text_with_folds(&input, &actual_folds),
            );
        });
    }

    fn render_text_with_folds(text: &str, folds: &[ConsoleFold]) -> String {
        let mut result = String::new();
        let mut offset = 0;
        for fold in folds {
            result.push_str(&text[offset..usize::from(fold.range.start())]);
            result.push_str(&fold.placeholder);
            offset = usize::from(fold.range.end());
        }
        result.push_str(&text[offset..]);
        result
    }

    fn create_console_fold_input(text: &str) -> (String, Vec<ConsoleFold>) {
        let mut expected_folds = Vec::new();
        let mut input = String::new();
        let mut current: Option<(String, TextSize)> = None;
        for line in trim_indent(text).split('\n') {
            if line.starts_with("//foldstart") {
                let placeholder = line.strip_prefix("//foldstart ").unwrap_or(line).trim();
                current = Some((placeholder.to_owned(), TextSize::of(input.as_str())));
            } else if line.starts_with("//foldend") {
                let (placeholder, start) = current
                    .take()
                    .expect("`//foldend` without a preceding `//foldstart`");
                let end = TextSize::of(input.as_str()) - TextSize::from(1);
                expected_folds.push(ConsoleFold {
                    placeholder,
                    range: TextRange::new(start, end),
                });
            } else {
                input.push_str(line);
                input.push('\n');
            }
        }
        assert!(
            current.is_none(),
            "`//foldstart` without a matching `//foldend`"
        );
        (input, expected_folds)
    }
}

/// The name of the file of a code fragment, the `LightVirtualFile` of `RsCodeFragment`.
pub const CODE_FRAGMENT_FILE_NAME: &str = "fragment.rs";

test_base!(
    /// `RsCodeFragmentCompletionTestBase` with `RsCodeFragmentCompletionTestFixture`: completion
    /// in a code fragment made by the Kotlin constructor `constructor` (e.g.
    /// `RsDebuggerExpressionCodeFragment`) in the context of the element at the caret of a file.
    RsCodeFragmentCompletionTestBase {
        constructor: String
    }
);

impl RsCodeFragmentCompletionTestBase {
    pub fn new(constructor: &str) -> RsCodeFragmentCompletionTestBase {
        RsCodeFragmentCompletionTestBase {
            base: RsTestBase::new(),
            constructor: constructor.to_owned(),
        }
    }

    /// `RsCodeFragmentCompletionTestFixture.prepare(Data(context, fragment))`: the context in
    /// `main.rs`, then the fragment in the context of the element at its caret opened in the
    /// editor; returns the file and caret offset of the context.
    #[track_caller]
    fn prepare(fixture: &mut TestFixture, context: &str, fragment: &str) -> (FileId, TextSize) {
        let context = trim_indent(context);
        assert!(
            has_caret_marker(&context),
            "Please, add `/*caret*/` or `<caret>` marker to\n{context}"
        );
        let file = fixture.inline_main(&context);
        assert!(
            fragment.contains("<caret>"),
            "Please, add `<caret>` marker to\n{fragment}"
        );
        let offset = fixture.caret_offset();
        fixture.configure_by_text_named(CODE_FRAGMENT_FILE_NAME, fragment);
        (file, offset)
    }

    /// The lookup strings of a basic completion in the fragment, or `None` when its single
    /// variant was inserted, like `myFixture.completeBasic()`.
    #[track_caller]
    fn complete(
        &self,
        fixture: &mut TestFixture,
        context: &str,
        fragment: &str,
    ) -> Option<Vec<String>> {
        let (file, offset) = Self::prepare(fixture, context, fragment);
        let hooks = fixture.hooks().clone();
        let outcome = fixture.with_editor(|db, editor| {
            expect_hook(hooks.complete_in_code_fragment(
                db,
                editor,
                file,
                offset,
                &self.constructor,
                1,
                false,
            ))
        });
        match outcome {
            CompletionOutcome::Lookup(variants) => {
                Some(variants.into_iter().map(|it| it.lookup_string).collect())
            }
            CompletionOutcome::Inserted => None,
        }
    }

    /// `checkContainsCompletion(context, fragment, variant)`.
    #[track_caller]
    pub fn check_contains_completion(&self, context: &str, fragment: &str, variant: &str) {
        self.base.run(|fixture| {
            let lookups = self
                .complete(fixture, context, fragment)
                .unwrap_or_else(|| {
                    panic!(
                        "Expected completions that contain [{variant}], but no completions found"
                    )
                });
            assert!(
                lookups.iter().any(|it| it == variant),
                "Expected completions that contain {variant}, but got {lookups:?}"
            );
        });
    }

    /// `checkNotContainsCompletion(context, fragment, variant)`.
    #[track_caller]
    pub fn check_not_contains_completion(&self, context: &str, fragment: &str, variant: &str) {
        self.base.run(|fixture| {
            let lookups = self.complete(fixture, context, fragment).unwrap_or_else(|| {
                panic!("Expected completions that don't contain [{variant}], but got single variant")
            });
            assert!(
                lookups.iter().all(|it| it != variant),
                "Expected completions that don't contain {variant}, but got {lookups:?}"
            );
        });
    }
}

/// Whether an error of `annotations` hides the less severe highlight of `range`,
/// `UpdateHighlightersUtil.isWarningCoveredByError`: the error contains the range and precedes it
/// in the order of `BY_ACTUAL_START_OFFSET_NO_DUPS`.
fn is_covered_by_error(annotations: &[Annotation], range: TextRange) -> bool {
    annotations.iter().any(|it| {
        it.severity == HighlightSeverity::Error
            && it.range.contains_range(range)
            && (it.range.start() < range.start() || it.range.end() <= range.end())
    })
}

/// The highlight tag of an annotation: the color name for semantic highlighting, else the
/// severity marker.
pub fn annotation_to_marker(annotation: &Annotation) -> HighlightMarker {
    let tag = match (annotation.severity, annotation.text_attributes) {
        (HighlightSeverity::Information | HighlightSeverity::TextAttributes, Some(color)) => {
            color.name()
        }
        (HighlightSeverity::Error, _) if annotation.after_end_of_line => {
            crate::markers::END_LINE_HIGHLIGHT_MARKER
        }
        (HighlightSeverity::Warning, _) if annotation.after_end_of_line => {
            crate::markers::END_LINE_WARNING_MARKER
        }
        (HighlightSeverity::Error, _) => crate::markers::ERROR_MARKER,
        (HighlightSeverity::Warning, _) => crate::markers::WARNING_MARKER,
        (HighlightSeverity::WeakWarning, _) => crate::markers::WEAK_WARNING_MARKER,
        (HighlightSeverity::Information | HighlightSeverity::TextAttributes, None) => {
            crate::markers::INFO_MARKER
        }
    };
    HighlightMarker::new(tag, annotation.range, annotation.message.clone())
}

test_base!(
    /// `RsAnnotationTestBase` with `RsAnnotationTestFixture`: the base of
    /// [`RsAnnotatorTestBase`] and [`RsInspectionsTestBase`].
    RsAnnotationTestBase { request: HighlightRequest, extra_tags: Vec<SmolStr> }
);

/// `RsAnnotatorTestBase(annotatorClass)`.
pub type RsAnnotatorTestBase = RsAnnotationTestBase;

/// `RsInspectionsTestBase(inspectionClass)`.
pub type RsInspectionsTestBase = RsAnnotationTestBase;

/// The flags of `checkByText`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighlightFlags {
    pub check_warn: bool,
    pub check_info: bool,
    pub check_weak_warn: bool,
    pub ignore_extra_highlighting: bool,
}

impl Default for HighlightFlags {
    fn default() -> HighlightFlags {
        HighlightFlags {
            check_warn: true,
            check_info: false,
            check_weak_warn: false,
            ignore_extra_highlighting: false,
        }
    }
}

impl HighlightFlags {
    pub const ERRORS: HighlightFlags = HighlightFlags {
        check_warn: false,
        check_info: false,
        check_weak_warn: false,
        ignore_extra_highlighting: false,
    };
    pub const WARNINGS: HighlightFlags = HighlightFlags {
        check_warn: true,
        check_info: false,
        check_weak_warn: true,
        ignore_extra_highlighting: false,
    };
    pub const INFO: HighlightFlags = HighlightFlags {
        check_warn: false,
        check_info: true,
        check_weak_warn: false,
        ignore_extra_highlighting: false,
    };
}

impl RsAnnotationTestBase {
    pub fn with_annotators(annotators: &[&str]) -> RsAnnotationTestBase {
        RsAnnotationTestBase {
            base: RsTestBase::new().test_wrapping(TestWrapping::None),
            request: HighlightRequest {
                annotators: annotators.iter().map(SmolStr::new).collect(),
                ..HighlightRequest::default()
            },
            extra_tags: Vec::new(),
        }
    }

    pub fn with_inspection(inspection: &str) -> RsAnnotationTestBase {
        RsAnnotationTestBase {
            base: RsTestBase::new(),
            request: HighlightRequest {
                inspections: vec![SmolStr::new(inspection)],
                ..HighlightRequest::default()
            },
            extra_tags: Vec::new(),
        }
    }

    /// Sets the option `name` of `inspection`, e.g. `inspection.ignoreWithoutQuickFix = false`.
    pub fn inspection_option(
        mut self,
        inspection: &str,
        name: &str,
        value: serde_json::Value,
    ) -> RsAnnotationTestBase {
        self.request.inspection_options.push(InspectionOption {
            inspection: SmolStr::new(inspection),
            name: SmolStr::new(name),
            value,
        });
        self
    }

    /// `registerSeverities(RsColor.values().map { it.testSeverity })`.
    pub fn register_color_severities(mut self) -> RsAnnotationTestBase {
        self.extra_tags = RsColor::ALL
            .iter()
            .map(|it| SmolStr::new(it.name()))
            .collect();
        self
    }

    fn tags(&self) -> Vec<&str> {
        crate::markers::STANDARD_HIGHLIGHT_TAGS
            .iter()
            .copied()
            .chain(self.extra_tags.iter().map(SmolStr::as_str))
            .collect()
    }

    fn request(&self, fixture: &TestFixture) -> HighlightRequest {
        let mut request = self.request.clone();
        let config = fixture.highlight_request();
        request.inspections.extend(config.inspections);
        request.batch_mode |= config.batch_mode;
        request
    }

    #[track_caller]
    fn check_warning_flags(content: &str, flags: HighlightFlags) {
        if content.contains("</warning>") || content.contains("/*warning**/") {
            assert!(flags.check_warn, "Use `checkWarn = true`");
        }
        if content.contains("</weak_warning>") || content.contains("/*weak_warning**/") {
            assert!(flags.check_weak_warn, "Use `checkWeakWarn = true`");
        }
    }

    /// Configures `text` (markup with highlighting tags) and returns the expected markup.
    #[track_caller]
    fn configure(&self, fixture: &mut TestFixture, text: &str) -> HighlightMarkup {
        let tags = self.tags();
        let text = trim_indent(text);
        let source = if fixture.config().test_wrapping == TestWrapping::None {
            text
        } else {
            replace_highlighting_xml_tags_with_rust_comments(&text, &tags)
        };
        let mut expected = None;
        fixture.inline_file_with(&source, "main.rs", |wrapped| {
            let xml = replace_highlighting_comments_with_xml_tags(wrapped, &tags);
            expected = Some(parse_highlighting(&extract_carets(&xml).text, &tags));
            parse_highlighting(&xml, &tags).text
        });
        expected.expect("invariant: the transform ran")
    }

    #[track_caller]
    fn check_highlighting(
        &self,
        fixture: &TestFixture,
        expected: &HighlightMarkup,
        flags: HighlightFlags,
    ) {
        let annotations = expect_hook(fixture.hooks().highlight(
            fixture.db(),
            fixture.file_id(),
            &self.request(fixture),
        ));
        let injected = match fixture
            .hooks()
            .injected_fragments(fixture.db(), fixture.file_id())
        {
            Err(HookError::Unwired(_)) => Vec::new(),
            result => expect_hook(result),
        };
        let actual: Vec<HighlightMarker> = annotations
            .iter()
            .map(annotation_to_marker)
            .chain(
                injected
                    .into_iter()
                    .filter(|range| !is_covered_by_error(&annotations, *range))
                    .map(|range| HighlightMarker::new(INJECT_MARKER, range, None)),
            )
            .collect();
        let check = HighlightCheck {
            check_warnings: flags.check_warn,
            check_infos: flags.check_info,
            check_weak_warnings: flags.check_weak_warn,
            ignore_extra_highlighting: flags.ignore_extra_highlighting,
            extra_tags: self.extra_tags.clone(),
        };
        check.assert_matches(expected, &actual);
    }

    /// `checkByText(text, checkWarn, checkInfo, checkWeakWarn, ignoreExtraHighlighting)`.
    #[track_caller]
    pub fn check_by_text_with(&self, text: &str, flags: HighlightFlags) {
        Self::check_warning_flags(text, flags);
        self.base.run(|fixture| {
            let expected = self.configure(fixture, text);
            self.check_highlighting(fixture, &expected, flags);
        });
    }

    /// `RsReferenceImporterTest.doTest(before, after, enabled)`: with
    /// `addUnambiguousImportsOnTheFly = enabled`, highlights `before` twice allowing
    /// modifications and checks that the text became `after`.
    #[track_caller]
    pub fn check_unambiguous_imports_on_the_fly(&self, before: &str, after: &str, enabled: bool) {
        self.base.run(|fixture| {
            fixture
                .code_insight_settings()
                .write()
                .add_unambiguous_imports_on_the_fly = enabled;
            fixture.configure_by_text(before);
            let request = self.request(fixture);
            let hooks = fixture.hooks().clone();
            for _ in 0..2 {
                fixture.with_editor(|db, editor| {
                    expect_hook(hooks.highlight_allowing_modifications(db, editor, &request))
                });
            }
            fixture.unwrap_test_wrapping();
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    /// `checkByCodeFragment(context, fragment, fragmentConstructor, checkWarn, checkInfo,
    /// checkWeakWarn)`: the highlighting markup of a code fragment made by `constructor` in the
    /// context of the element at the caret of `context`.
    #[track_caller]
    pub fn check_by_code_fragment(
        &self,
        context: &str,
        fragment: &str,
        constructor: &str,
        flags: HighlightFlags,
    ) {
        let tags = self.tags();
        self.base.run(|fixture| {
            fixture.inline_main(&trim_indent(context));
            let expected = parse_highlighting(fragment, &tags);
            let annotations = expect_hook(fixture.hooks().highlight_code_fragment(
                fixture.db(),
                fixture.file_id(),
                fixture.caret_offset(),
                constructor,
                &expected.text,
                &self.request(fixture),
            ));
            let actual: Vec<HighlightMarker> =
                annotations.iter().map(annotation_to_marker).collect();
            let check = HighlightCheck {
                check_warnings: flags.check_warn,
                check_infos: flags.check_info,
                check_weak_warnings: flags.check_weak_warn,
                ignore_extra_highlighting: flags.ignore_extra_highlighting,
                extra_tags: self.extra_tags.clone(),
            };
            check.assert_matches(&expected, &actual);
        });
    }

    #[track_caller]
    pub fn check_by_text(&self, text: &str) {
        self.check_by_text_with(text, HighlightFlags::default());
    }

    #[track_caller]
    pub fn check_errors(&self, text: &str) {
        self.check_by_text_with(text, HighlightFlags::ERRORS);
    }

    #[track_caller]
    pub fn check_warnings(&self, text: &str) {
        self.check_by_text_with(text, HighlightFlags::WARNINGS);
    }

    #[track_caller]
    pub fn check_info(&self, text: &str) {
        self.check_by_text_with(text, HighlightFlags::INFO);
    }

    /// `checkByFileTree(text)`: highlighting of the file with the caret in a multi-file
    /// project, by default loading no other syntax tree (`stubOnly`).
    #[track_caller]
    pub fn check_by_file_tree(&self, text: &str, flags: HighlightFlags, stub_only: bool) {
        Self::check_warning_flags(text, flags);
        let tags = self.tags();
        let xml = replace_highlighting_comments_with_xml_tags(text, &tags);
        self.base.run(|fixture| {
            let project = fixture.configure_by_file_tree(&xml);
            if stub_only {
                let caret_file = project.file_with_caret().to_owned();
                fixture.check_ast_not_loaded(move |path| {
                    !path.as_str().ends_with(&caret_file) && !path.is_macro()
                });
            }
            let markup = parse_highlighting(&fixture.file_text(), &tags);
            let file_id = fixture.file_id();
            fixture.allow_ast_loading();
            let relative = fixture
                .file_path()
                .relative_to(fixture.project_dir())
                .expect("invariant: the open file is in the project");
            fixture.write_file(&relative, &markup.text);
            fixture.configure_from_temp_project_file(&relative);
            debug_assert_eq!(file_id, fixture.file_id());
            self.check_highlighting(fixture, &markup, flags);
        });
    }

    /// `checkDontTouchAstInOtherFiles(text, checkInfo, filePath)`: highlighting of `file_path`
    /// (`main.rs` by default) in the project of `text` must not load the syntax tree of any other
    /// file. Warnings are not checked.
    #[track_caller]
    pub fn check_dont_touch_ast_in_other_files(
        &self,
        text: &str,
        check_info: bool,
        file_path: Option<&str>,
    ) {
        let tags = self.tags();
        let file_path = file_path.unwrap_or("main.rs").to_owned();
        self.base.run(|fixture| {
            fixture.create_file_tree(&file_tree_from_text(text));
            fixture.configure_from_temp_project_file(&file_path);
            let markup = parse_highlighting(&fixture.file_text(), &tags);
            fixture.write_file(&file_path, &markup.text);
            let test_file = file_path.clone();
            fixture.check_ast_not_loaded(move |path| !path.as_str().ends_with(&test_file));
            fixture.configure_from_temp_project_file(&file_path);
            let flags = HighlightFlags {
                check_warn: false,
                check_info,
                check_weak_warn: false,
                ignore_extra_highlighting: false,
            };
            self.check_highlighting(fixture, &markup, flags);
        });
    }

    /// `configureByFileTree(text)`: creates the project of `text` and opens the file with the
    /// caret. Returns the project and the highlighting markup of the opened file, stripped from
    /// the file if `strip_markup`.
    #[track_caller]
    fn configure_by_file_tree_with_markup(
        &self,
        fixture: &mut TestFixture,
        text: &str,
        strip_markup: bool,
    ) -> (TestProject, HighlightMarkup) {
        let tags = self.tags();
        let xml = replace_highlighting_comments_with_xml_tags(text, &tags);
        let project = fixture.configure_by_file_tree(&xml);
        let markup = parse_highlighting(&fixture.file_text(), &tags);
        if strip_markup {
            let relative = fixture
                .file_path()
                .relative_to(fixture.project_dir())
                .expect("invariant: the open file is in the project");
            let with_carets = fixture.editor_text_with_carets(true, true);
            fixture.write_file(&relative, &parse_highlighting(&with_carets, &tags).text);
            fixture.configure_from_temp_project_file(&relative);
        }
        (project, markup)
    }

    /// `checkFixByFileTree(fixName, before, after, checkWarn, checkInfo, checkWeakWarn,
    /// stubOnly)`: with `stub_only`, highlighting must not access the syntax tree of files
    /// other than the one with the caret and macro expansions.
    #[track_caller]
    pub fn check_fix_by_file_tree(
        &self,
        fix_name: &str,
        before: &str,
        after: &str,
        flags: HighlightFlags,
        stub_only: bool,
    ) {
        self.base.run(|fixture| {
            self.fix_by_file_tree(fixture, fix_name, before, after, flags, stub_only)
        });
    }

    /// The body of [`RsAnnotationTestBase::check_fix_by_file_tree`] in `fixture`.
    #[track_caller]
    pub fn fix_by_file_tree(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        before: &str,
        after: &str,
        flags: HighlightFlags,
        stub_only: bool,
    ) {
        Self::check_warning_flags(before, flags);
        let (project, expected) = self.configure_by_file_tree_with_markup(fixture, before, true);
        if stub_only {
            let caret_file = project.file_with_caret().to_owned();
            fixture.check_ast_not_loaded(move |path| {
                !path.as_str().ends_with(&caret_file) && !path.is_macro()
            });
        }
        self.check_highlighting(fixture, &expected, flags);
        fixture.allow_ast_loading();
        Self::apply_fix(fixture, &self.request(fixture), fix_name);
        fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
    }

    /// `checkFixByFileTreeWithoutHighlighting(fixName, before, after)`.
    #[track_caller]
    pub fn check_fix_by_file_tree_without_highlighting(
        &self,
        fix_name: &str,
        before: &str,
        after: &str,
    ) {
        self.base.run(|fixture| {
            self.fix_by_file_tree_without_highlighting(fixture, fix_name, before, after)
        });
    }

    #[track_caller]
    fn fix_by_file_tree_without_highlighting(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        before: &str,
        after: &str,
    ) {
        self.configure_by_file_tree_with_markup(fixture, before, false);
        Self::apply_fix(fixture, &self.request(fixture), fix_name);
        fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
    }

    /// `checkFixAvailableInSelectionOnly(fixName, before, checkWarn, checkInfo,
    /// checkWeakWarn)`: the fix is offered exactly at the offsets inside a `<selection>`, both
    /// ends included. Passes without checking under a test wrapping, like
    /// `RsAnnotationTestFixture`.
    #[track_caller]
    pub fn check_fix_available_in_selection_only(
        &self,
        fix_name: &str,
        before: &str,
        flags: HighlightFlags,
    ) {
        self.base.run(|fixture| {
            if fixture.config().test_wrapping != TestWrapping::None {
                return;
            }
            let expected = self.configure(
                fixture,
                &before.replace("<selection>", "<selection><caret>"),
            );
            self.check_highlighting(
                fixture,
                &expected,
                HighlightFlags {
                    ignore_extra_highlighting: false,
                    ..flags
                },
            );
            let request = self.request(fixture);
            check_available_in_selections_only(fixture, |fixture| {
                Self::filter_available_intentions(fixture, &request, fix_name).len() == 1
            });
        });
    }

    /// `filterAvailableIntentions(hint)`: the available fixes and intentions whose text starts
    /// with `hint`.
    #[track_caller]
    fn filter_available_intentions(
        fixture: &mut TestFixture,
        request: &HighlightRequest,
        hint: &str,
    ) -> Vec<String> {
        let hooks = fixture.hooks().clone();
        let available = fixture
            .with_editor(|db, editor| expect_hook(hooks.available_intentions(db, editor, request)));
        available
            .into_iter()
            .filter(|it| it.starts_with(hint))
            .collect()
    }

    /// `findSingleIntention(fixName)` followed by `launchAction`.
    #[track_caller]
    fn apply_fix(fixture: &mut TestFixture, request: &HighlightRequest, fix_name: &str) {
        let matching = Self::filter_available_intentions(fixture, request, fix_name);
        let hooks = fixture.hooks().clone();
        let [action] = matching.as_slice() else {
            let available = fixture.with_editor(|db, editor| {
                expect_hook(hooks.available_intentions(db, editor, request))
            });
            panic!("Expected a single `{fix_name}` intention, available: {available:?}");
        };
        fixture.with_editor(|db, editor| {
            expect_hook(hooks.apply_intention(db, editor, request, action))
        });
    }

    #[track_caller]
    fn check_fix_is_not_available(&self, fixture: &mut TestFixture, fix_name: &str) {
        let request = self.request(fixture);
        assert!(
            Self::filter_available_intentions(fixture, &request, fix_name).is_empty(),
            "Fix {fix_name} should not be possible to apply."
        );
    }

    /// `checkFixByText(fixName, before, after, checkWarn, checkInfo, checkWeakWarn)`.
    #[track_caller]
    pub fn check_fix_by_text_with(
        &self,
        fix_name: &str,
        before: &str,
        after: &str,
        flags: HighlightFlags,
    ) {
        self.base
            .run(|fixture| self.fix_by_text(fixture, fix_name, before, after, flags));
    }

    #[track_caller]
    fn fix_by_text(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        before: &str,
        after: &str,
        flags: HighlightFlags,
    ) {
        Self::check_warning_flags(before, flags);
        let expected = self.configure(fixture, before);
        self.check_highlighting(fixture, &expected, flags);
        Self::apply_fix(fixture, &self.request(fixture), fix_name);
        fixture.unwrap_test_wrapping();
        fixture.check_result(&replace_caret_marker(&trim_indent(after)));
    }

    /// `checkFixByTextWithLiveTemplate(fixName, before, toType, after, checkWarn, checkInfo,
    /// checkWeakWarn)`: the fix starts a template, which typing `to_type` finishes.
    #[track_caller]
    pub fn check_fix_by_text_with_live_template(
        &self,
        fix_name: &str,
        before: &str,
        to_type: &str,
        after: &str,
        flags: HighlightFlags,
    ) {
        self.base.run(|fixture| {
            Self::check_warning_flags(before, flags);
            let expected = self.configure(fixture, before);
            self.check_highlighting(fixture, &expected, flags);
            Self::apply_fix(fixture, &self.request(fixture), fix_name);
            assert!(
                fixture.editor().template_state().is_some(),
                "no template is running after `{fix_name}`"
            );
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, to_type)));
            assert!(
                fixture.editor().template_state().is_none(),
                "the template is still running after typing {to_type:?}"
            );
            fixture.unwrap_test_wrapping();
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    #[track_caller]
    pub fn check_fix_by_text(&self, fix_name: &str, before: &str, after: &str) {
        self.check_fix_by_text_with(fix_name, before, after, HighlightFlags::default());
    }

    /// `checkFixByTextWithoutHighlighting(fixName, before, after)`.
    #[track_caller]
    pub fn check_fix_by_text_without_highlighting(
        &self,
        fix_name: &str,
        before: &str,
        after: &str,
    ) {
        self.base
            .run(|fixture| self.fix_by_text_without_highlighting(fixture, fix_name, before, after));
    }

    #[track_caller]
    fn fix_by_text_without_highlighting(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        before: &str,
        after: &str,
    ) {
        self.configure(fixture, before);
        Self::apply_fix(fixture, &self.request(fixture), fix_name);
        fixture.unwrap_test_wrapping();
        fixture.check_result(&replace_caret_marker(&trim_indent(after)));
    }

    /// `checkFixIsUnavailable(fixName, text, ...)`.
    #[track_caller]
    pub fn check_fix_is_unavailable_with(&self, fix_name: &str, text: &str, flags: HighlightFlags) {
        self.base
            .run(|fixture| self.fix_is_unavailable(fixture, fix_name, text, flags));
    }

    #[track_caller]
    fn fix_is_unavailable(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        text: &str,
        flags: HighlightFlags,
    ) {
        Self::check_warning_flags(text, flags);
        let expected = self.configure(fixture, text);
        self.check_highlighting(fixture, &expected, flags);
        self.check_fix_is_not_available(fixture, fix_name);
    }

    /// `checkFixIsUnavailableByFileTree(fixName, text, ..., stubOnly)`.
    #[track_caller]
    pub fn check_fix_is_unavailable_by_file_tree(
        &self,
        fix_name: &str,
        text: &str,
        flags: HighlightFlags,
        stub_only: bool,
    ) {
        self.base.run(|fixture| {
            self.fix_is_unavailable_by_file_tree(fixture, fix_name, text, flags, stub_only)
        });
    }

    #[track_caller]
    fn fix_is_unavailable_by_file_tree(
        &self,
        fixture: &mut TestFixture,
        fix_name: &str,
        text: &str,
        flags: HighlightFlags,
        stub_only: bool,
    ) {
        Self::check_warning_flags(text, flags);
        let (project, expected) = self.configure_by_file_tree_with_markup(fixture, text, true);
        if stub_only {
            let caret_file = project.file_with_caret().to_owned();
            fixture.check_ast_not_loaded(move |path| {
                !path.as_str().ends_with(&caret_file) && !path.is_macro()
            });
        }
        self.check_highlighting(fixture, &expected, flags);
        fixture.allow_ast_loading();
        self.check_fix_is_not_available(fixture, fix_name);
    }

    #[track_caller]
    pub fn check_fix_is_unavailable(&self, fix_name: &str, text: &str) {
        self.check_fix_is_unavailable_with(fix_name, text, HighlightFlags::default());
    }
}

test_base!(
    /// `AutoImportFixTestBase`: `RsInspectionsTestBase(RsUnresolvedReferenceInspection::class)`
    /// checking `AutoImportFix` with `ignoreWithoutQuickFix = false`.
    AutoImportFixTestBase {}
);

impl Default for AutoImportFixTestBase {
    fn default() -> AutoImportFixTestBase {
        AutoImportFixTestBase::new()
    }
}

impl AutoImportFixTestBase {
    const INSPECTION: &str = "RsUnresolvedReferenceInspection";

    pub fn new() -> AutoImportFixTestBase {
        AutoImportFixTestBase {
            base: RsTestBase::new(),
        }
    }

    fn annotation_base(&self) -> RsAnnotationTestBase {
        let mut annotation = RsAnnotationTestBase::with_inspection(Self::INSPECTION)
            .inspection_option(Self::INSPECTION, "ignoreWithoutQuickFix", false.into());
        annotation.base = self.base.clone();
        annotation
    }

    fn fix_name() -> String {
        AutoImportFix::intention_name()
    }

    /// `checkNoChangeAfterOptimizeImports`.
    #[track_caller]
    fn check_no_change_after_optimize_imports(fixture: &mut TestFixture) {
        fixture.commit_editor();
        let text = fixture.file_text();
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| {
            expect_hook(hooks.perform_editor_action(db, editor, "OptimizeImports"))
        });
        fixture.check_result(&text);
    }

    /// `doTest(checkOptimizeImports, action)`.
    #[track_caller]
    fn do_test(
        &self,
        check_optimize_imports: bool,
        action: impl Fn(&RsAnnotationTestBase, &mut TestFixture, &str),
    ) {
        let annotation = self.annotation_base();
        let fix_name = Self::fix_name();
        annotation.run(|fixture| {
            action(&annotation, fixture, &fix_name);
            if check_optimize_imports {
                Self::check_no_change_after_optimize_imports(fixture);
            }
        });
    }

    /// `checkAutoImportFixIsUnavailable(text)`.
    #[track_caller]
    pub fn check_auto_import_fix_is_unavailable(&self, text: &str) {
        self.do_test(false, |annotation, fixture, fix_name| {
            annotation.fix_is_unavailable(fixture, fix_name, text, HighlightFlags::default())
        });
    }

    /// `checkAutoImportFixIsUnavailableByFileTree(text)`.
    #[track_caller]
    pub fn check_auto_import_fix_is_unavailable_by_file_tree(&self, text: &str) {
        self.do_test(false, |annotation, fixture, fix_name| {
            annotation.fix_is_unavailable_by_file_tree(
                fixture,
                fix_name,
                text,
                HighlightFlags::default(),
                true,
            )
        });
    }

    /// `checkAutoImportFixByText(before, after, checkOptimizeImports)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_text(
        &self,
        before: &str,
        after: &str,
        check_optimize_imports: bool,
    ) {
        self.do_test(check_optimize_imports, |annotation, fixture, fix_name| {
            annotation.fix_by_text(fixture, fix_name, before, after, HighlightFlags::default())
        });
    }

    /// `checkAutoImportFixByTextWithoutHighlighting(before, after)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_text_without_highlighting(&self, before: &str, after: &str) {
        self.do_test(true, |annotation, fixture, fix_name| {
            annotation.fix_by_text_without_highlighting(fixture, fix_name, before, after)
        });
    }

    /// `checkAutoImportFixByFileTree(before, after, checkOptimizeImports)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_file_tree(
        &self,
        before: &str,
        after: &str,
        check_optimize_imports: bool,
    ) {
        self.do_test(check_optimize_imports, |annotation, fixture, fix_name| {
            let flags = HighlightFlags::default();
            annotation.fix_by_file_tree(fixture, fix_name, before, after, flags, true)
        });
    }

    /// `checkAutoImportFixByFileTreeWithoutHighlighting(before, after)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_file_tree_without_highlighting(
        &self,
        before: &str,
        after: &str,
    ) {
        self.do_test(true, |annotation, fixture, fix_name| {
            annotation.fix_by_file_tree_without_highlighting(fixture, fix_name, before, after)
        });
    }

    /// `checkAutoImportFixByTextWithMultipleChoice(before, expectedElements, choice, after)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_text_with_multiple_choice(
        &self,
        before: &str,
        expected_elements: &[&str],
        choice: &str,
        after: &str,
    ) {
        self.do_test(true, |annotation, fixture, fix_name| {
            check_auto_import_with_multiple_choice(expected_elements, Some(choice), || {
                annotation.fix_by_text(fixture, fix_name, before, after, HighlightFlags::default())
            });
        });
    }

    /// `checkAutoImportFixByFileTreeWithMultipleChoice(before, expectedElements, choice,
    /// after)`.
    #[track_caller]
    pub fn check_auto_import_fix_by_file_tree_with_multiple_choice(
        &self,
        before: &str,
        expected_elements: &[&str],
        choice: &str,
        after: &str,
    ) {
        self.do_test(true, |annotation, fixture, fix_name| {
            check_auto_import_with_multiple_choice(expected_elements, Some(choice), || {
                let flags = HighlightFlags::default();
                annotation.fix_by_file_tree(fixture, fix_name, before, after, flags, true)
            });
        });
    }

    /// `checkAutoImportVariantsByText(before, expectedElements)`: the fix offers exactly the
    /// paths `expected_elements` to choose from.
    #[track_caller]
    pub fn check_auto_import_variants_by_text(&self, before: &str, expected_elements: &[&str]) {
        self.do_test(true, |annotation, fixture, fix_name| {
            check_auto_import_with_multiple_choice(expected_elements, None, || {
                annotation.configure(fixture, before);
                RsAnnotationTestBase::apply_fix(fixture, &annotation.request(fixture), fix_name);
            });
        });
    }
}

/// The import chooser of `checkAutoImportWithMultipleChoice`: records the offered paths and
/// chooses `choice`.
struct MockImportItemUi {
    choice: Option<String>,
    offered: std::sync::Mutex<Option<Vec<String>>>,
}

impl ImportItemUi for MockImportItemUi {
    fn choose_item(&self, _db: &RoverDb, items: &[ImportCandidate]) -> Option<ImportCandidate> {
        let offered: Vec<String> = items
            .iter()
            .map(|it| it.info.use_path().to_owned())
            .collect();
        let chosen = self.choice.as_deref().map(|choice| {
            items
                .iter()
                .find(|it| it.info.use_path() == choice)
                .cloned()
                .unwrap_or_else(|| panic!("Can't find `{choice}` in `{offered:?}`"))
        });
        *self.offered.lock().expect("invariant: not poisoned") = Some(offered);
        chosen
    }
}

/// `checkAutoImportWithMultipleChoice(expectedElements, choice, action)`: `action` asks to
/// choose among exactly `expected_elements`, and `choice` is chosen.
#[track_caller]
fn check_auto_import_with_multiple_choice(
    expected_elements: &[&str],
    choice: Option<&str>,
    action: impl FnOnce(),
) {
    let ui = Arc::new(MockImportItemUi {
        choice: choice.map(str::to_owned),
        offered: std::sync::Mutex::new(None),
    });
    with_mock_import_item_ui(ui.clone(), action);
    let offered = ui
        .offered
        .lock()
        .expect("invariant: not poisoned")
        .take()
        .expect("`chooseItem` was not called");
    assert_eq!(expected_elements, offered.as_slice());
}

/// Checks that `is_available` holds exactly at the offsets of the open file inside a
/// selection, both ends included, the loop of `checkAvailableInSelectionOnly`.
#[track_caller]
fn check_available_in_selections_only(
    fixture: &mut TestFixture,
    is_available: impl Fn(&mut TestFixture) -> bool,
) {
    let selections = fixture.all_selections();
    let text = fixture.file_text();
    for (pos, _) in text.char_indices() {
        let pos = TextSize::of(&text[..pos]);
        fixture.editor_mut().move_caret_to_offset(pos);
        let expect_available = selections
            .iter()
            .any(|it| it.start() <= pos && pos <= it.end());
        let available = is_available(fixture);
        let state = |available: bool| {
            if available {
                "available"
            } else {
                "unavailable"
            }
        };
        assert!(
            available == expect_available,
            "Expect {}, actually {} at `{}/*caret*/{}`",
            state(expect_available),
            state(available),
            &text[..usize::from(pos)],
            &text[usize::from(pos)..]
        );
    }
}

test_base!(
    /// `RsIntentionTestBase(intentionClass)`.
    RsIntentionTestBase {
        intention: SmolStr,
        file_name: String
    }
);

impl RsIntentionTestBase {
    pub fn new(intention: &str) -> RsIntentionTestBase {
        RsIntentionTestBase {
            base: RsTestBase::new(),
            intention: SmolStr::new(intention),
            file_name: "main.rs".to_owned(),
        }
    }

    /// The `fileName` of the file the tests configure, `main.rs` by default.
    pub fn in_file(mut self, file_name: &str) -> RsIntentionTestBase {
        self.file_name = file_name.to_owned();
        self
    }

    fn is_available(fixture: &mut TestFixture, intention: &str) -> bool {
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| {
            expect_hook(hooks.is_intention_available(db, editor, intention))
        })
    }

    /// `launchAction()`: invokes the intention at the caret, failing if it is unavailable.
    /// Returns the preview text when the intention supports previews.
    #[track_caller]
    pub fn launch(&self, fixture: &mut TestFixture) -> Option<String> {
        let hooks = fixture.hooks().clone();
        let intention = self.intention.clone();
        let available = Self::is_available(fixture, &intention);
        assert!(available, "Failed to find `{intention}` intention");
        fixture
            .with_editor(|db, editor| expect_hook(hooks.invoke_intention(db, editor, &intention)))
    }

    /// `doAvailableTest(before, after)`.
    #[track_caller]
    pub fn do_available_test(&self, before: &str, after: &str) {
        self.do_available_test_with_preview(before, after, None);
    }

    /// `doAvailableTest(before, after, preview)`: the preview of the intention is `preview`, or
    /// the result when `None`.
    #[track_caller]
    pub fn do_available_test_with_preview(&self, before: &str, after: &str, preview: Option<&str>) {
        self.base
            .run(|fixture| self.check_available(fixture, before, after, preview));
    }

    /// `AddFmtStringArgumentIntentionTest.doTest(before, after, fragmentText)`: the intention
    /// adds `fragment_text` as the new format argument.
    #[track_caller]
    pub fn do_add_fmt_string_argument_test(&self, before: &str, after: &str, fragment_text: &str) {
        static FRAGMENT_TEXT_LOCK: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
        let _guard = FRAGMENT_TEXT_LOCK.lock();
        self.base.run(|fixture| {
            expect_hook(
                fixture
                    .hooks()
                    .set_add_fmt_string_argument_text(fragment_text),
            );
            self.check_available(fixture, before, after, None);
        });
    }

    #[track_caller]
    fn check_available(
        &self,
        fixture: &mut TestFixture,
        before: &str,
        after: &str,
        preview: Option<&str>,
    ) {
        let before = trim_indent(before);
        assert!(
            has_caret_marker(&before),
            "Please, add `/*caret*/` or `<caret>` marker to\n{before}"
        );
        fixture.inline_file(&before, &self.file_name);
        let actual_preview = self.launch(fixture);
        fixture.unwrap_test_wrapping();
        fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        if let (Some(expected), Some(actual)) = (preview, actual_preview) {
            assert_same_lines(&trim_indent(expected), &actual);
        }
    }

    /// `AddImportForPatternIntentionTest.checkAutoImportVariantsByText(before,
    /// expectedElements)`: the intention offers exactly the paths `expected_elements` to import
    /// and, as none is chosen, leaves `before` unchanged.
    #[track_caller]
    pub fn check_auto_import_variants_by_text(&self, before: &str, expected_elements: &[&str]) {
        self.base.run(|fixture| {
            let before = trim_indent(before);
            check_auto_import_with_multiple_choice(expected_elements, None, || {
                fixture.inline_file(&before, &self.file_name);
                self.launch(fixture);
                fixture.unwrap_test_wrapping();
                fixture.check_result(&replace_caret_marker(&before));
            });
        });
    }

    /// `doAvailableSymmetricTest(before, after)`: the intention turns `before` into `after` and
    /// back, ignoring the caret in the results.
    #[track_caller]
    pub fn do_available_symmetric_test(&self, before: &str, after: &str) {
        self.do_available_test(before, &after.replace("/*caret*/", ""));
        self.do_available_test(after, &before.replace("/*caret*/", ""));
    }

    /// `doAvailableTestWithLiveTemplate(before, toType, after)`: the intention starts a
    /// template, which typing `to_type` finishes.
    #[track_caller]
    pub fn do_available_test_with_live_template(&self, before: &str, to_type: &str, after: &str) {
        self.base.run(|fixture| {
            let before = trim_indent(before);
            assert!(
                has_caret_marker(&before),
                "Please, add `/*caret*/` or `<caret>` marker to\n{before}"
            );
            fixture.inline_file(&before, &self.file_name);
            self.launch(fixture);
            assert!(
                fixture.editor().template_state().is_some(),
                "no template is running after the intention"
            );
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, to_type)));
            assert!(
                fixture.editor().template_state().is_none(),
                "the template is still running after typing {to_type:?}"
            );
            fixture.unwrap_test_wrapping();
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    /// `doUnavailableTest(before)`.
    #[track_caller]
    pub fn do_unavailable_test(&self, before: &str) {
        self.base.run(|fixture| {
            fixture.inline_file(before, &self.file_name);
            let intention = &self.intention;
            let available = Self::is_available(fixture, intention);
            assert!(!available, "\"{intention}\" should not be available");
        });
    }

    /// `checkAvailableInSelectionOnly(code)`: the intention is available exactly at the
    /// offsets inside a `<selection>`, both ends included.
    #[track_caller]
    pub fn check_available_in_selection_only(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_file(
                &code.replace("<selection>", "<selection><caret>"),
                &self.file_name,
            );
            check_available_in_selections_only(fixture, |fixture| {
                Self::is_available(fixture, &self.intention)
            });
        });
    }

    /// Creates `before`, launches the intention at the caret and compares the project with
    /// `after`, like `ExtractInlineModuleIntentionTest.doTest(before, after)`.
    #[track_caller]
    pub fn do_test_with_trees(&self, before: &FileTree, after: &FileTree) {
        self.base.run(|fixture| {
            fixture.create_and_open_file_with_caret_marker(before);
            self.launch(fixture);
            after.assert_equals(fixture.db(), fixture.project_dir());
        });
    }

    /// `ToggleFeatureIntentionTest.doTest(code, featureName, initialState)`: with the feature
    /// `feature_name` of the workspace package set to `initial_state`, the intention at the caret
    /// of `code` flips its state, without a preview.
    #[track_caller]
    pub fn do_toggle_feature_test(
        &self,
        code: &str,
        feature_name: &str,
        initial_state: FeatureState,
    ) {
        self.base.run(|fixture| {
            let service = fixture.cargo_projects().service().clone();
            let cargo_project = single_project(service.as_ref());
            let feature = single_workspace_package(fixture)
                .features()
                .find(|it| it.name.as_str() == feature_name)
                .unwrap_or_else(|| panic!("Feature {feature_name} not found in test"));
            service.modify_features(
                &cargo_project,
                &FxHashSet::from_iter([feature]),
                initial_state,
            );

            fixture.inline_file(&trim_indent(code), &self.file_name);
            let preview = self.launch(fixture);

            assert_eq!(
                Some(!initial_state),
                single_workspace_package(fixture)
                    .feature_state()
                    .get(feature_name)
                    .copied()
            );
            assert!(
                preview.is_none(),
                "Expected no intention preview for `{}`",
                self.intention
            );
        });
    }

    /// `doAvailableTestWithFileTreeComplete(before, after)`.
    #[track_caller]
    pub fn do_available_test_with_file_tree(&self, before: &str, after: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_file_tree(before);
            self.launch(fixture);
            fixture.unwrap_test_wrapping();
            fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
        });
    }
}

test_base!(
    /// `RsFormatterTestBase`.
    RsFormatterTestBase {}
);

impl Default for RsFormatterTestBase {
    fn default() -> Self {
        RsFormatterTestBase::new()
    }
}

impl RsFormatterTestBase {
    pub fn new() -> RsFormatterTestBase {
        RsFormatterTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTextTest(before, after)`: reformats the whole file.
    #[track_caller]
    pub fn do_text_test(&self, before: &str, after: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(&trim_indent(before));
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.reformat(db, editor, None)));
            fixture.check_result(&trim_indent(after));
        });
    }

    /// `checkNotChanged(text)`.
    #[track_caller]
    pub fn check_not_changed(&self, text: &str) {
        self.do_text_test(text, text);
    }

    /// `doTest()` with the golden files `<name>.rs` and `<name>_after.rs`.
    #[track_caller]
    pub fn do_test(&self, test_name: &str) {
        self.do_test_in(dirs::FORMATTER, test_name);
    }

    /// `doTest()` with the golden files of the base path `base_path`, `getBasePath()`.
    #[track_caller]
    pub fn do_test_in(&self, base_path: &str, test_name: &str) {
        let case = GoldenDir::new(base_path).case(test_name);
        let before = case.load("rs");
        let after_case = GoldenDir::at(case.path("rs").parent().expect("a fixture directory"))
            .case(&format!("{}_after", case.name()));
        let after = after_case.load("rs");
        self.do_text_test(&before, &after);
    }
}

test_base!(
    /// `RsRefactoringTestBase`: a refactoring invoked at the caret.
    RsRefactoringTestBase {
        kind: SmolStr,
        options: serde_json::Value
    }
);

impl RsRefactoringTestBase {
    pub fn new(kind: &str, options: serde_json::Value) -> RsRefactoringTestBase {
        RsRefactoringTestBase {
            base: RsTestBase::new(),
            kind: SmolStr::new(kind),
            options,
        }
    }

    #[track_caller]
    fn perform(&self, fixture: &mut TestFixture, options: serde_json::Value) {
        let hooks = fixture.hooks().clone();
        let request = RefactoringRequest {
            kind: self.kind.clone(),
            options,
        };
        fixture.with_editor(|db, editor| expect_hook(hooks.refactor(db, editor, &request)));
    }

    /// `checkByText(before, after) { refactor }`, or a directory check for `//-` fixtures.
    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str) {
        self.do_test_with_trim(before, after, true);
    }

    /// Like [`RsRefactoringTestBase::do_test`] for a single-file fixture, with the options
    /// computed from the configured fixture, e.g. from the elements at its markers.
    #[track_caller]
    pub fn do_test_with_options(
        &self,
        before: &str,
        after: &str,
        options: impl Fn(&TestFixture) -> serde_json::Value,
    ) {
        self.base.run(|fixture| {
            check_by_text(
                fixture,
                &trim_indent(before),
                &trim_indent(after),
                "main.rs",
                |it| {
                    let options = options(it);
                    self.perform(it, options)
                },
            );
        });
    }

    /// Like [`RsRefactoringTestBase::do_test`], trimming the indent of single-file fixtures
    /// only if `trim` is set, like `checkEditorAction(..., trimIndent)`.
    #[track_caller]
    pub fn do_test_with_trim(&self, before: &str, after: &str, trim: bool) {
        let trim_if_needed = |text: &str| {
            if trim {
                trim_indent(text)
            } else {
                text.to_owned()
            }
        };
        self.base.run(|fixture| {
            if before.contains("//-") {
                fixture.configure_by_file_tree(before);
                self.perform(fixture, self.options.clone());
                fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
            } else {
                check_by_text(
                    fixture,
                    &trim_if_needed(before),
                    &trim_if_needed(after),
                    "main.rs",
                    |it| self.perform(it, self.options.clone()),
                );
            }
        });
    }

    /// The refactoring fails with a panic (an error hint in IntelliJ).
    #[track_caller]
    pub fn do_error_test(&self, code: &str) -> String {
        let message = std::cell::RefCell::new(String::new());
        self.check_error(code, |it| *message.borrow_mut() = it.to_owned());
        message.into_inner()
    }

    /// Like [`RsRefactoringTestBase::do_error_test`], checking the error message inside the
    /// test run.
    #[track_caller]
    pub fn check_error(&self, code: &str, check: impl Fn(&str)) {
        self.base.run(|fixture| {
            fixture.inline_main(&trim_indent(code));
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                self.perform(fixture, self.options.clone())
            }));
            match result {
                Ok(()) => panic!("No error was raised by the `{}` refactoring", self.kind),
                Err(payload) if payload.is::<crate::hooks::HookError>() => {
                    std::panic::resume_unwind(payload)
                }
                Err(payload) => check(&crate::util::panic_message(payload.as_ref())),
            }
        });
    }
}

test_base!(
    /// `RenameTest`: `myFixture.renameElement(myFixture.elementAtCaret, newName)`, checked by
    /// text or by directory.
    RsRenameTestBase {}
);

impl Default for RsRenameTestBase {
    fn default() -> Self {
        RsRenameTestBase::new()
    }
}

impl RsRenameTestBase {
    pub fn new() -> RsRenameTestBase {
        RsRenameTestBase {
            base: RsTestBase::new(),
        }
    }

    /// Renames the element at the caret, a `RenameProcessor` refusing to proceed on conflicts
    /// with `BaseRefactoringProcessor.ConflictsInTestsException`; `search_in_comments` renames
    /// the occurrences in comments and strings too.
    fn rename(
        fixture: &mut TestFixture,
        new_name: &str,
        search_in_comments: bool,
    ) -> HookResult<()> {
        let hooks = fixture.hooks().clone();
        let request = RefactoringRequest {
            kind: SmolStr::new_static("rename"),
            options: serde_json::json!({
                "new_name": new_name,
                "search_in_comments": search_in_comments,
            }),
        };
        fixture.with_editor(|db, editor| hooks.refactor(db, editor, &request))
    }

    /// `doTest(newName, before, after)`: `checkByText(before, after) { renameElement(
    /// elementAtCaret, newName, searchInComments = true, searchTextOccurrences = true) }`.
    #[track_caller]
    pub fn do_test(&self, new_name: &str, before: &str, after: &str) {
        self.base.run(|fixture| {
            check_by_text(
                fixture,
                &trim_indent(before),
                &trim_indent(after),
                "main.rs",
                |it| expect_hook(Self::rename(it, new_name, true)),
            );
        });
    }

    /// `doTestByFileTree(newName, before, after)`: `checkByDirectory(before, after)` renaming
    /// at the caret of the file with the caret.
    #[track_caller]
    pub fn do_test_by_file_tree(&self, new_name: &str, before: &str, after: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_file_tree(before);
            expect_hook(Self::rename(fixture, new_name, false));
            fixture.check_file_tree(&file_tree_from_text(&replace_caret_marker(after)));
        });
    }

    /// `doTestWithConflicts(newName, code, conflicts)`: the rename is refused with exactly
    /// `conflicts`.
    #[track_caller]
    pub fn do_test_with_conflicts(&self, new_name: &str, code: &str, conflicts: &[&str]) {
        self.base.run(|fixture| {
            let code = trim_indent(code);
            fixture.inline_main(&code);
            match Self::rename(fixture, new_name, true) {
                Ok(()) => {
                    fixture.unwrap_test_wrapping();
                    fixture.check_result(&replace_caret_marker(&code));
                    panic!("Conflicts {conflicts:?} missing");
                }
                Err(HookError::Conflicts(actual)) => {
                    let actual: BTreeSet<&str> = actual.iter().map(String::as_str).collect();
                    let expected: BTreeSet<&str> = conflicts.iter().copied().collect();
                    assert_eq!(actual, expected);
                }
                Err(error) => expect_hook(Err(error)),
            }
        });
    }
}

test_base!(
    /// `RsInlineTestBase`: the `Inline` refactoring.
    RsInlineTestBase {}
);

impl Default for RsInlineTestBase {
    fn default() -> Self {
        RsInlineTestBase::new()
    }
}

impl RsInlineTestBase {
    pub fn new() -> RsInlineTestBase {
        RsInlineTestBase {
            base: RsTestBase::new(),
        }
    }

    fn refactoring(&self) -> RsRefactoringTestBase {
        RsRefactoringTestBase {
            base: self.base.clone(),
            kind: SmolStr::new("inline"),
            options: serde_json::Value::Null,
        }
    }

    /// `doTest(before, after)`.
    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str) {
        assert!(
            has_caret_marker(before),
            "`before` must have a caret marker"
        );
        self.refactoring().do_test(before, after);
    }

    /// `doUnavailableTest(code)`: the `Inline` action is disabled, no inline handler accepts
    /// the element at the caret.
    #[track_caller]
    pub fn do_unavailable_test(&self, code: &str) {
        self.refactoring().check_error(code, |message| {
            assert!(
                message.contains("There is no element to inline")
                    || message.contains("The element cannot be inlined"),
                "the `Inline` action should be disabled, but it failed with `{message}`"
            );
        });
    }

    /// `expectError<RefactoringErrorHintException>(code)`: the `Inline` action fails with an
    /// error hint.
    #[track_caller]
    pub fn expect_error(&self, code: &str) {
        assert!(has_caret_marker(code), "`code` must have a caret marker");
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let hooks = fixture.hooks().clone();
            let request = RefactoringRequest {
                kind: SmolStr::new_static("inline"),
                options: serde_json::Value::Null,
            };
            match fixture.with_editor(|db, editor| hooks.refactor(db, editor, &request)) {
                Ok(()) => panic!("Expected exception `RefactoringErrorHintException`"),
                Err(HookError::Failed(_)) => {}
                Err(error @ HookError::Conflicts(_)) => panic!(
                    "Expected exception `RefactoringErrorHintException`, got conflicts: {error}"
                ),
                Err(error) => expect_hook(Err(error)),
            }
        });
    }
}

test_base!(
    /// `RsInlineValueTest`: the `Inline` action with the inline mode answered by
    /// `withMockInlineValueMode`.
    RsInlineValueTestBase {}
);

impl Default for RsInlineValueTestBase {
    fn default() -> Self {
        RsInlineValueTestBase::new()
    }
}

impl RsInlineValueTestBase {
    pub fn new() -> RsInlineValueTestBase {
        RsInlineValueTestBase {
            base: RsTestBase::new(),
        }
    }

    fn refactoring(&self, mode: InlineValueMode) -> RsRefactoringTestBase {
        let mode = match mode {
            InlineValueMode::InlineThisOnly => "InlineThisOnly",
            InlineValueMode::InlineAllAndKeepOriginal => "InlineAllAndKeepOriginal",
            InlineValueMode::InlineAllAndRemoveOriginal => "InlineAllAndRemoveOriginal",
        };
        RsRefactoringTestBase {
            base: self.base.clone(),
            kind: SmolStr::new("inline"),
            options: serde_json::json!({ "mode": mode }),
        }
    }

    /// `doTest(before, after, mode)`: `checkEditorAction(before, after, "Inline")` under
    /// `withMockInlineValueMode(mode)`.
    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str, mode: InlineValueMode) {
        self.refactoring(mode).do_test(before, after);
    }

    /// `checkError(code, errorMessage)`: the `Inline` action fails with `error_message`.
    #[track_caller]
    pub fn check_error(&self, code: &str, error_message: &str) {
        self.refactoring(InlineValueMode::InlineAllAndRemoveOriginal)
            .check_error(code, |message| assert_eq!(error_message, message));
    }
}

test_base!(
    /// `RsExtractFunctionTest`: the `ExtractMethod` action on the selection, with the mock
    /// dialog answering a function name, its visibility and parameter overrides.
    RsExtractFunctionTestBase {}
);

impl Default for RsExtractFunctionTestBase {
    fn default() -> Self {
        RsExtractFunctionTestBase::new()
    }
}

/// The answers of the mock extract function dialog, `withMockExtractFunctionUi`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExtractFunctionAnswers {
    pub name: String,
    pub public: bool,
    /// Parameters to deselect, by name.
    pub no_selected: Vec<String>,
    /// Parameter mutability to force, by name.
    pub mutability_override: Vec<(String, bool)>,
}

impl ExtractFunctionAnswers {
    pub fn named(name: &str) -> ExtractFunctionAnswers {
        ExtractFunctionAnswers {
            name: name.to_owned(),
            ..ExtractFunctionAnswers::default()
        }
    }

    /// The options of the `extract_function` [`RefactoringRequest`].
    pub fn to_options(&self) -> serde_json::Value {
        let mutability: serde_json::Map<String, serde_json::Value> = self
            .mutability_override
            .iter()
            .map(|(name, mutable)| (name.clone(), serde_json::Value::Bool(*mutable)))
            .collect();
        serde_json::json!({
            "name": self.name,
            "public": self.public,
            "no_selected": self.no_selected,
            "mutability_override": mutability,
        })
    }
}

impl RsExtractFunctionTestBase {
    pub fn new() -> RsExtractFunctionTestBase {
        RsExtractFunctionTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, expected, name, pub, noSelected, mutabilityOverride)`: `/*selection*/`
    /// markers become `<selection>` markers and the texts are not trimmed.
    #[track_caller]
    pub fn do_test(&self, code: &str, expected: &str, answers: &ExtractFunctionAnswers) {
        RsRefactoringTestBase {
            base: self.base.clone(),
            kind: SmolStr::new("extract_function"),
            options: answers.to_options(),
        }
        .do_test_with_trim(&replace_selection_marker(code), expected, false);
    }
}

test_base!(
    /// `RsMoveTopLevelItemsTestBase`: moves the items at the caret or selection into the module
    /// marked with `/*target*/`.
    RsMoveTopLevelItemsTestBase {}
);

impl Default for RsMoveTopLevelItemsTestBase {
    fn default() -> Self {
        RsMoveTopLevelItemsTestBase::new()
    }
}

impl RsMoveTopLevelItemsTestBase {
    pub fn new() -> RsMoveTopLevelItemsTestBase {
        RsMoveTopLevelItemsTestBase {
            base: RsTestBase::new(),
        }
    }

    #[track_caller]
    fn target(fixture: &TestFixture, tree: &FileTree) -> serde_json::Value {
        let (path, text) = tree
            .files()
            .into_iter()
            .find_map(|(path, text)| {
                Some((path, text?.to_owned())).filter(|(_, it)| it.contains("/*target*/"))
            })
            .expect("No `/*target*/` marker");
        let offset = text
            .find("/*target*/")
            .expect("invariant: the marker is in the file");
        serde_json::json!({
            "target_file": fixture.path(&path).url(),
            "target_offset": offset,
        })
    }

    /// Creates `before`, opens the file with the caret or selection and performs the move into
    /// the module at the `/*target*/` marker.
    #[track_caller]
    fn perform_move(fixture: &mut TestFixture, before: &str) -> HookResult<()> {
        let tree = file_tree_from_text(before);
        let options = Self::target(fixture, &tree);
        Self::perform_move_with(fixture, &tree, options)
    }

    /// Creates `tree`, opens the file with the caret or selection and performs the move with
    /// `options`.
    #[track_caller]
    fn perform_move_with(
        fixture: &mut TestFixture,
        tree: &FileTree,
        options: serde_json::Value,
    ) -> HookResult<()> {
        let project = fixture.create_file_tree(tree);
        fixture.configure_from_temp_project_file(project.file_with_caret_or_selection());
        let hooks = fixture.hooks().clone();
        let request = RefactoringRequest {
            kind: SmolStr::new("move_top_level_items"),
            options,
        };
        fixture.with_editor(|db, editor| hooks.refactor(db, editor, &request))
    }

    /// `doTest(before, after)`.
    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str) {
        self.base.run(|fixture| {
            expect_hook(Self::perform_move(fixture, before));
            fixture.commit_editor();
            file_tree_from_text(after).assert_equals(fixture.db(), fixture.project_dir());
        });
    }

    /// `doTestCreateFile(targetFile, before, after)`: moves the items into the file at
    /// `target_file`, relative to the project directory, creating it when missing.
    #[track_caller]
    pub fn do_test_create_file(&self, target_file: &str, before: &str, after: &str) {
        self.base.run(|fixture| {
            let tree = file_tree_from_text(before);
            let options = serde_json::json!({
                "target_file_path": fixture.path(target_file).url(),
            });
            expect_hook(Self::perform_move_with(fixture, &tree, options));
            fixture.commit_editor();
            file_tree_from_text(after).assert_equals(fixture.db(), fixture.project_dir());
        });
    }

    /// `doTestConflictsError(before)`: the move is refused because of conflicts.
    #[track_caller]
    pub fn do_test_conflicts_error(&self, before: &str) {
        self.base
            .run(|fixture| match Self::perform_move(fixture, before) {
                Err(HookError::Conflicts(_)) => {}
                Ok(()) => panic!("Expected exception `ConflictsInTestsException`"),
                Err(error) => expect_hook(Err(error)),
            });
    }

    /// `doTestNoConflicts(before)`: the move is performed without conflicts.
    #[track_caller]
    pub fn do_test_no_conflicts(&self, before: &str) {
        self.base
            .run(|fixture| expect_hook(Self::perform_move(fixture, before)));
    }
}

/// A member offered by the trait member chooser of `ImplementMembersHandlerTest`, as
/// `ImplementMemberSelection(member, byDefault, isSelected)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImplementMemberSelection {
    /// The member as presented, e.g. `f() -> (R, R)`.
    pub member: String,
    /// Whether the chooser preselects the member.
    pub by_default: bool,
    /// Whether the user selects the member.
    pub is_selected: bool,
}

impl ImplementMemberSelection {
    /// A member selected by the user exactly when it is preselected.
    pub fn new(member: &str, by_default: bool) -> ImplementMemberSelection {
        ImplementMemberSelection {
            member: member.to_owned(),
            by_default,
            is_selected: by_default,
        }
    }

    pub fn selected(mut self, is_selected: bool) -> ImplementMemberSelection {
        self.is_selected = is_selected;
        self
    }
}

test_base!(
    /// `ImplementMembersHandlerTest`: the `ImplementMethods` action with a mocked trait member
    /// chooser.
    RsImplementMembersTestBase {}
);

impl Default for RsImplementMembersTestBase {
    fn default() -> Self {
        RsImplementMembersTestBase::new()
    }
}

impl RsImplementMembersTestBase {
    pub fn new() -> RsImplementMembersTestBase {
        RsImplementMembersTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, chooser, expected)`: the chooser offers exactly the `chooser` members,
    /// preselects those `byDefault` and implements those `isSelected`.
    #[track_caller]
    pub fn do_test(&self, code: &str, chooser: &[ImplementMemberSelection], expected: &str) {
        let rows: Vec<serde_json::Value> = chooser
            .iter()
            .map(|it| {
                serde_json::json!({
                    "member": it.member,
                    "by_default": it.by_default,
                    "is_selected": it.is_selected,
                })
            })
            .collect();
        RsRefactoringTestBase {
            base: self.base.clone(),
            kind: SmolStr::new("implement_members"),
            options: serde_json::json!({ "chooser": rows }),
        }
        .do_test(code, expected);
    }
}

/// A field offered by the struct member chooser of `RsGenerateBaseTest`, as
/// `MemberSelection(member, isSelected)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructMemberSelection {
    /// The field as presented, e.g. `a: i32`.
    pub member: String,
    /// Whether the user selects the field.
    pub is_selected: bool,
}

impl StructMemberSelection {
    pub fn new(member: &str, is_selected: bool) -> StructMemberSelection {
        StructMemberSelection {
            member: member.to_owned(),
            is_selected,
        }
    }
}

test_base!(
    /// `RsGenerateBaseTest`: the generate action `generateId` with a mocked struct member
    /// chooser.
    RsGenerateBaseTest {
        generate_id: String
    }
);

impl RsGenerateBaseTest {
    pub fn new(generate_id: &str) -> RsGenerateBaseTest {
        RsGenerateBaseTest {
            base: RsTestBase::new(),
            generate_id: generate_id.to_owned(),
        }
    }

    /// `doTest(code, chooser, expected)`: the chooser offers exactly the `chooser` members and
    /// the action generates code for those selected.
    #[track_caller]
    pub fn do_test(&self, code: &str, chooser: &[StructMemberSelection], expected: &str) {
        let rows: Vec<serde_json::Value> = chooser
            .iter()
            .map(|it| serde_json::json!({ "member": it.member, "is_selected": it.is_selected }))
            .collect();
        RsRefactoringTestBase {
            base: self.base.clone(),
            kind: SmolStr::new("generate"),
            options: serde_json::json!({ "action": self.generate_id, "chooser": rows }),
        }
        .do_test(code, expected);
    }

    /// `doUnavailableTest(code)`: the action is disabled at the caret.
    #[track_caller]
    pub fn do_unavailable_test(&self, code: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(&trim_indent(code));
            let hooks = fixture.hooks().clone();
            let enabled = expect_hook(fixture.with_editor(|db, editor| {
                hooks.is_editor_action_enabled(db, editor, &self.generate_id)
            }));
            assert!(!enabled, "`{}` is enabled", self.generate_id);
        });
    }
}

test_base!(
    /// `RsTypingTestBase`.
    RsTypingTestBase {}
);

impl Default for RsTypingTestBase {
    fn default() -> Self {
        RsTypingTestBase::new()
    }
}

impl RsTypingTestBase {
    pub fn new() -> RsTypingTestBase {
        RsTypingTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTestByText(before, after, c)`.
    #[track_caller]
    pub fn do_test_by_text(&self, before: &str, after: &str, c: char) {
        self.do_test_by_text_in(before, after, c, "main.rs");
    }

    #[track_caller]
    pub fn do_test_by_text_in(&self, before: &str, after: &str, c: char, file_name: &str) {
        self.base.run(|fixture| {
            check_by_text(
                fixture,
                &trim_indent(before),
                &trim_indent(after),
                file_name,
                |fixture| {
                    let hooks = fixture.hooks().clone();
                    fixture.run_for_each_caret(|fixture| {
                        fixture.with_editor(|db, editor| {
                            expect_hook(hooks.type_text(db, editor, c.encode_utf8(&mut [0; 4])))
                        })
                    });
                },
            );
        });
    }

    /// `RsEnterInLineCommentHandlerTest.doDoctestTestByText(before, after)`: types a newline
    /// into an inline `lib.rs` whose caret must be in a doctest injection.
    #[track_caller]
    pub fn do_doctest_test_by_text(&self, before: &str, after: &str) {
        self.base.run(|fixture| {
            let mut injected = false;
            check_by_text(
                fixture,
                &trim_indent(before),
                &trim_indent(after),
                "lib.rs",
                |fixture| {
                    let caret = fixture.caret_offset();
                    injected = expect_hook(
                        fixture
                            .hooks()
                            .injected_fragments(fixture.db(), fixture.file_id()),
                    )
                    .iter()
                    .any(|range| range.contains_inclusive(caret));
                    let hooks = fixture.hooks().clone();
                    fixture
                        .with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, "\n")));
                },
            );
            assert!(injected, "No doctest injection found");
        });
    }

    /// `doTest(c)`: types `c` into the golden file of the test `test_name` in `data_path`.
    #[track_caller]
    pub fn do_test_by_file(&self, data_path: &str, test_name: &str, c: char) {
        self.base.run(|fixture| {
            check_by_file(fixture, data_path, test_name, |fixture| {
                let hooks = fixture.hooks().clone();
                fixture.run_for_each_caret(|fixture| {
                    fixture.with_editor(|db, editor| {
                        expect_hook(hooks.type_text(db, editor, c.encode_utf8(&mut [0; 4])))
                    })
                });
            });
        });
    }

    /// `RsBraceMatcherTest.doTest(before, type, after)`: types `c` into `before`, configured
    /// verbatim, and checks the result against `after`.
    #[track_caller]
    pub fn do_test_type_verbatim(&self, before: &str, c: char, after: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("main.rs", before);
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| {
                expect_hook(hooks.type_text(db, editor, c.encode_utf8(&mut [0; 4])))
            });
            fixture.check_result(after);
        });
    }

    /// `RsBraceMatcherTest.doMatch(source, coBrace)`: the brace at the caret of `source`,
    /// configured verbatim, matches the last occurrence of `co_brace`.
    #[track_caller]
    pub fn do_match(&self, source: &str, co_brace: &str) {
        let expected = source
            .replace("<caret>", "")
            .rfind(co_brace)
            .map(|it| TextSize::try_from(it).expect("a small file"));
        self.base.run(|fixture| {
            fixture.configure_by_text_named("main.rs", source);
            let actual = expect_hook(fixture.hooks().matched_brace_offset(
                fixture.db(),
                fixture.editor(),
                true,
            ));
            assert_eq!(actual, expected, "matched brace offset in\n{source}");
        });
    }

    /// `RsBraceMatcherTest.noMatch(source)`: the brace at the caret of `source`, configured
    /// verbatim, has no matching brace forward.
    #[track_caller]
    pub fn do_no_match(&self, source: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("main.rs", source);
            let actual = expect_hook(fixture.hooks().matched_brace_offset(
                fixture.db(),
                fixture.editor(),
                true,
            ));
            assert_eq!(actual, None, "unexpected brace match in\n{source}");
        });
    }

    /// `RsEnterInStringLiteralHandlerTest.doTest(before, after)`: types a newline into an
    /// inline `main.rs` that must have a caret marker.
    #[track_caller]
    pub fn do_test_enter_with_caret(&self, before: &str, after: &str) {
        let before = trim_indent(before);
        assert!(
            has_caret_marker(&before),
            "Please, add `/*caret*/` or `<caret>` marker to\n{before}"
        );
        self.base.run(|fixture| {
            fixture.inline_main(&before);
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, "\n")));
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }
}

test_base!(
    /// `RsSurrounderTestBase(surrounder)`.
    RsSurrounderTestBase { surrounder: String }
);

impl RsSurrounderTestBase {
    pub fn new(surrounder: &str) -> RsSurrounderTestBase {
        RsSurrounderTestBase {
            base: RsTestBase::new(),
            surrounder: surrounder.to_owned(),
        }
    }

    #[track_caller]
    fn check_applicability(&self, fixture: &mut TestFixture, applicable: bool) {
        if !fixture.editor().has_selection() {
            let editor = fixture.editor_mut();
            let caret = usize::from(editor.caret_offset());
            let text = editor.text();
            let start = text[..caret].rfind('\n').map_or(0, |it| it + 1);
            let end = text[caret..]
                .find('\n')
                .map_or(text.len(), |it| caret + it + 1);
            editor.set_selection(TextSize::from(start as u32), TextSize::from(end as u32));
        }
        let hooks = fixture.hooks().clone();
        let surrounders =
            fixture.with_editor(|db, editor| expect_hook(hooks.surrounders(db, editor)));
        assert!(
            surrounders.contains(&self.surrounder) == applicable,
            "surrounder {} be applicable to given selection",
            if applicable { "should" } else { "shouldn't" }
        );
    }

    /// `doTest(before, after)`.
    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("main.rs", before);
            self.check_applicability(fixture, true);
            let hooks = fixture.hooks().clone();
            let surrounder = self.surrounder.clone();
            fixture.with_editor(|db, editor| {
                expect_hook(hooks.surround_with(db, editor, &surrounder))
            });
            fixture.check_result(after);
        });
    }

    /// `doTestNotApplicable(before)`.
    #[track_caller]
    pub fn do_test_not_applicable(&self, before: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("main.rs", before);
            self.check_applicability(fixture, false);
        });
    }
}

test_base!(
    /// `RsPostfixTemplateTest(postfixTemplateClass, postfixTemplateName)`.
    RsPostfixTemplateTestBase { template_class: String, template_name: Option<String> }
);

impl RsPostfixTemplateTestBase {
    pub fn new(template_class: &str, template_name: Option<&str>) -> RsPostfixTemplateTestBase {
        RsPostfixTemplateTestBase {
            base: RsTestBase::new(),
            template_class: template_class.to_owned(),
            template_name: template_name.map(str::to_owned),
        }
    }

    /// `InlineFile(code).withCaret()`.
    #[track_caller]
    fn inline_file_with_caret(fixture: &mut TestFixture, code: &str) {
        assert!(
            has_caret_marker(code),
            "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
        );
        fixture.inline_main(code);
    }

    #[track_caller]
    fn check_applicability(&self, fixture: &mut TestFixture, test_case: &str, applicable: bool) {
        fixture.commit_editor();
        let hooks = fixture.hooks().clone();
        let result = fixture.with_editor(|db, editor| {
            expect_hook(hooks.is_postfix_template_applicable(
                db,
                editor,
                &self.template_class,
                self.template_name.as_deref(),
            ))
        });
        assert!(
            result == applicable,
            "postfixTemplate {} be applicable to given case:\n\n{test_case}",
            if applicable { "should" } else { "shouldn't" }
        );
    }

    #[track_caller]
    fn type_text(fixture: &mut TestFixture, text: &str) {
        let hooks = fixture.hooks().clone();
        fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, text)));
    }

    /// `myFixture.checkHighlighting(false, false, false)`: the errors of the open file are the
    /// ones of the highlighting markup in its text.
    #[track_caller]
    fn check_errors(fixture: &mut TestFixture) {
        fixture.commit_editor();
        let expected = parse_highlighting(
            &fixture.file_text(),
            crate::markers::STANDARD_HIGHLIGHT_TAGS,
        );
        let annotations = expect_hook(fixture.hooks().highlight(
            fixture.db(),
            fixture.file_id(),
            &fixture.highlight_request(),
        ));
        let actual: Vec<HighlightMarker> = annotations.iter().map(annotation_to_marker).collect();
        let check = HighlightCheck {
            check_warnings: false,
            check_infos: false,
            check_weak_warnings: false,
            ignore_extra_highlighting: false,
            extra_tags: Vec::new(),
        };
        check.assert_matches(&expected, &actual);
    }

    #[track_caller]
    fn do_test_with_action(
        &self,
        before: &str,
        after: &str,
        check_syntax_errors: bool,
        action: impl Fn(&mut TestFixture),
    ) {
        let before = trim_indent(before);
        let after = replace_caret_marker(&trim_indent(after));
        self.base.run(|fixture| {
            Self::inline_file_with_caret(fixture, &before);
            self.check_applicability(fixture, &before, true);
            Self::type_text(fixture, "\t");
            action(fixture);
            if check_syntax_errors {
                Self::check_errors(fixture);
            }
            fixture.check_result(&after);
        });
    }

    /// `doTest(before, after, checkSyntaxErrors)`.
    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str, check_syntax_errors: bool) {
        self.do_test_with_action(before, after, check_syntax_errors, |_| {});
    }

    /// `doTestWithLiveTemplate(before, toType, after, checkSyntaxErrors)`.
    #[track_caller]
    pub fn do_test_with_live_template(
        &self,
        before: &str,
        to_type: &str,
        after: &str,
        check_syntax_errors: bool,
    ) {
        self.do_test_with_action(before, after, check_syntax_errors, |fixture| {
            assert!(
                fixture.editor().template_state().is_some(),
                "a live template should be running"
            );
            Self::type_text(fixture, to_type);
            assert!(
                fixture.editor().template_state().is_none(),
                "the live template should be finished"
            );
        });
    }

    /// `doTestNotApplicable(testCase)`.
    #[track_caller]
    pub fn do_test_not_applicable(&self, test_case: &str) {
        self.base.run(|fixture| {
            Self::inline_file_with_caret(fixture, test_case);
            self.check_applicability(fixture, test_case, false);
        });
    }
}

test_base!(
    /// `RsJoinLinesHandlerTestBase`: the `EditorJoinLines` action.
    RsJoinLinesHandlerTestBase {}
);

impl Default for RsJoinLinesHandlerTestBase {
    fn default() -> Self {
        RsJoinLinesHandlerTestBase::new()
    }
}

impl RsJoinLinesHandlerTestBase {
    pub const ACTION_ID: &'static str = "EditorJoinLines";

    pub fn new() -> RsJoinLinesHandlerTestBase {
        RsJoinLinesHandlerTestBase {
            base: RsTestBase::new(),
        }
    }

    #[track_caller]
    pub fn do_test_raw(&self, before: &str, after: &str) {
        check_editor_action(&self.base, before, after, Self::ACTION_ID, false);
    }

    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str) {
        self.do_test_raw(&trim_indent(before), &trim_indent(after));
    }
}

test_base!(
    /// `RsSmartEnterProcessorTest`: the `EditorCompleteStatement` action.
    RsSmartEnterProcessorTestBase {}
);

impl Default for RsSmartEnterProcessorTestBase {
    fn default() -> Self {
        RsSmartEnterProcessorTestBase::new()
    }
}

impl RsSmartEnterProcessorTestBase {
    pub const ACTION_ID: &'static str = "EditorCompleteStatement";

    pub fn new() -> RsSmartEnterProcessorTestBase {
        RsSmartEnterProcessorTestBase {
            base: RsTestBase::new(),
        }
    }

    #[track_caller]
    pub fn do_test(&self, before: &str, after: &str) {
        check_editor_action(&self.base, before, after, Self::ACTION_ID, true);
    }
}

test_base!(
    /// `RsStatementUpDownMoverTestBase`.
    RsStatementUpDownMoverTestBase {}
);

impl Default for RsStatementUpDownMoverTestBase {
    fn default() -> Self {
        RsStatementUpDownMoverTestBase::new()
    }
}

impl RsStatementUpDownMoverTestBase {
    pub const MOVE_DOWN: &'static str = "MoveStatementDown";
    pub const MOVE_UP: &'static str = "MoveStatementUp";

    pub fn new() -> RsStatementUpDownMoverTestBase {
        RsStatementUpDownMoverTestBase {
            base: RsTestBase::new(),
        }
    }

    #[track_caller]
    fn do_test(fixture: &mut TestFixture, before: &str, after: &str, action_id: &str) {
        check_editor_action_in(
            fixture,
            &(trim_indent(before) + "\n"),
            &(trim_indent(after) + "\n"),
            action_id,
            false,
        );
    }

    #[track_caller]
    fn move_down_and_back_up_in(fixture: &mut TestFixture, down: &str, up: &str) {
        Self::do_test(fixture, down, up, Self::MOVE_DOWN);
        Self::do_test(fixture, up, down, Self::MOVE_UP);
    }

    #[track_caller]
    pub fn move_down(&self, before: &str, after: &str) {
        self.base
            .run(|fixture| Self::do_test(fixture, before, after, Self::MOVE_DOWN));
    }

    #[track_caller]
    pub fn move_up(&self, before: &str, after: &str) {
        self.base
            .run(|fixture| Self::do_test(fixture, before, after, Self::MOVE_UP));
    }

    /// Both moves run in one editor, which keeps the caret when `up` has no caret marker.
    #[track_caller]
    pub fn move_down_and_back_up(&self, down: &str, up: &str) {
        self.base
            .run(|fixture| Self::move_down_and_back_up_in(fixture, down, up));
    }

    /// `RsItemUpDownMoverTest.doTest`: for every item kind, substitutes the item for the
    /// `/*item*/` placeholder of `before` and `after` and moves it down and back up.
    #[track_caller]
    pub fn do_item_test(&self, before: &str, after: &str) {
        self.base.run(|fixture| {
            for item in UP_DOWN_MOVER_ITEMS {
                let before = replace_item_placeholder(before, item);
                let after = replace_item_placeholder(after, item);
                Self::move_down_and_back_up_in(fixture, &before, &after);
            }
        });
    }
}

const ITEM_PLACEHOLDER: &str = "/*item*/";

/// The items `RsItemUpDownMoverTest.doTest` moves over its fixtures.
const UP_DOWN_MOVER_ITEMS: &[&str] = &[
    r#"
        struct /*caret*/ A {
            test: u32
        }
    "#,
    r#"
        struct /*caret*/ A;
    "#,
    r#"
        #[derive(Debug)]
        struct /*caret*/ A {
            test: u32
        }
    "#,
    r#"
        fn /*caret*/test() {

        }
    "#,
    r#"
        fn <selection>test() {</selection>

        }
    "#,
    r#"
        #[test]
        fn /*caret*/test() {

        }
    "#,
    r#"
        fn /*caret*/test() { }
    "#,
    r#"
        impl /*caret*/Test {

        }
    "#,
    r#"
        trait /*caret*/Test {

        }
    "#,
    r#"
        mod /*caret*/test {

        }
    "#,
    r#"
        test! /*caret*/ {

        }
    "#,
    r#"
        test! /*caret*/ ();
    "#,
    r#"
        macro_rules! test/*caret*/ {

        }
    "#,
    r#"
        use test::{
            test
        };
    "#,
];

/// Replaces the indented `/*item*/` placeholder of `text` with `item`, indented the same way.
#[track_caller]
fn replace_item_placeholder(text: &str, item: &str) -> String {
    let text = trim_indent(text);
    let indent = kotlin_lines(&text)
        .into_iter()
        .find_map(|line| line.find(ITEM_PLACEHOLDER).map(|at| &line[..at]))
        .unwrap_or_else(|| panic!("no `{ITEM_PLACEHOLDER}` placeholder in:\n{text}"));
    let replacement = kotlin_lines(&trim_indent(item))
        .into_iter()
        .map(|line| format!("{indent}{line}"))
        .collect::<Vec<_>>()
        .join("\n");
    text.replace(&format!("{indent}{ITEM_PLACEHOLDER}"), &replacement)
}

test_base!(
    /// `RsLineMarkerProviderTestBase` with `LineMarkerTestHelper`: lines end with
    /// `// - tooltip1,tooltip2` for the expected gutter markers.
    RsLineMarkerProviderTestBase {}
);

impl Default for RsLineMarkerProviderTestBase {
    fn default() -> Self {
        RsLineMarkerProviderTestBase::new()
    }
}

/// The `(line, tooltip)` pairs of `// - a,b` comments, sorted.
pub fn expected_line_markers(text: &str, comment_prefix: &str) -> Vec<(usize, String)> {
    let marker = format!("{comment_prefix} - ");
    let mut result: Vec<(usize, String)> = text
        .split('\n')
        .enumerate()
        .filter_map(|(index, line)| {
            let at = line.find(&marker)?;
            Some(
                line[at + marker.len()..]
                    .trim()
                    .split(',')
                    .map(|it| (index, it.to_owned()))
                    .collect::<Vec<_>>(),
            )
        })
        .flatten()
        .collect();
    result.sort();
    result
}

fn join_markers(markers: &[(usize, String)]) -> String {
    markers
        .iter()
        .map(|(line, tooltip)| format!("({line}, {tooltip})"))
        .collect::<Vec<_>>()
        .join(" | ")
}

impl RsLineMarkerProviderTestBase {
    pub fn new() -> RsLineMarkerProviderTestBase {
        RsLineMarkerProviderTestBase {
            base: RsTestBase::new(),
        }
    }

    #[track_caller]
    fn check(fixture: &mut TestFixture) {
        Self::check_with_method_separators(fixture, None);
    }

    #[track_caller]
    fn check_with_method_separators(
        fixture: &mut TestFixture,
        show_method_separators: Option<bool>,
    ) {
        fixture.update_macro_expansions();
        let text = fixture.file_text();
        let expected = expected_line_markers(&text, fixture.comment_prefix());
        let line_index = rover_base::text::LineIndex::new(&text);
        let line_of =
            |offset: TextSize| line_index.line_col(offset).map_or(0, |it| it.line as usize);
        let markers = expect_hook(
            fixture
                .hooks()
                .line_markers(fixture.db(), fixture.file_id()),
        );
        let mut actual: Vec<(usize, String)> = markers
            .iter()
            .map(|it| {
                (
                    line_of(it.range.start()),
                    it.tooltip.clone().unwrap_or_else(|| "null".to_owned()),
                )
            })
            .collect();
        if let Some(show_method_separators) = show_method_separators {
            let separators = expect_hook(fixture.hooks().method_line_separators(
                fixture.db(),
                fixture.file_id(),
                show_method_separators,
            ));
            actual.extend(
                separators
                    .iter()
                    .map(|it| (line_of(it.start()), "null".to_owned())),
            );
        }
        actual.sort();
        assert_eq!(join_markers(&expected), join_markers(&actual));
    }

    /// `doTestByText(source)`, configured as `lib.rs`.
    #[track_caller]
    pub fn do_test_by_text(&self, source: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("lib.rs", source);
            Self::check(fixture);
        });
    }

    /// `RsMethodLineSeparatorProviderTest.doTest(source, showMethodSeparator)`: `doTestByText`
    /// with `DaemonCodeAnalyzerSettings.SHOW_METHOD_SEPARATORS` set to `show_method_separators`.
    #[track_caller]
    pub fn do_method_separator_test(&self, source: &str, show_method_separators: bool) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("lib.rs", source);
            Self::check_with_method_separators(fixture, Some(show_method_separators));
        });
    }

    /// `RsImplsLineMarkerProviderTest.doPopupTest(code, expectedItems)`: `InlineFile(code)`, then
    /// the navigation handler of the first gutter at the caret must render `expected_items`.
    #[track_caller]
    pub fn do_popup_test(&self, code: &str, expected_items: &[&str]) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let caret = fixture.caret_offset();
            let markers = expect_hook(
                fixture
                    .hooks()
                    .line_markers(fixture.db(), fixture.file_id()),
            );
            let index = markers
                .iter()
                .position(|it| it.range.start() <= caret && caret <= it.range.end())
                .expect("no gutter at the caret");
            let rendered_impls = expect_hook(fixture.hooks().line_marker_rendered_impls(
                fixture.db(),
                fixture.file_id(),
                index,
            ));
            assert_eq!(expected_items, rendered_impls);
        });
    }

    /// `doTestByFileTree(filePath, builder)`.
    #[track_caller]
    pub fn do_test_by_file_tree(
        &self,
        file_path: &str,
        build: impl Fn(&mut crate::file_tree::FileTreeBuilder),
    ) {
        let tree = file_tree(build);
        self.base.run(|fixture| {
            fixture.create_file_tree(&tree);
            fixture.configure_from_temp_project_file(file_path);
            Self::check(fixture);
        });
    }

    /// `CargoFeatureLineMarkerProviderTest.doTest(featureName, source)`: `doTestByFileTree` on a
    /// workspace package with the manifest `source` and an optional dependency `foo`, then the
    /// navigation handler of the first `Toggle feature `featureName`` marker must flip the state
    /// of the feature in the workspace package.
    #[track_caller]
    pub fn do_cargo_feature_toggle_test(&self, feature_name: &str, source: &str) {
        let tree = file_tree(|b| {
            b.toml("Cargo.toml", source);
            b.dir("src", |b| {
                b.rust("lib.rs", "");
            });
            b.dir("foo", |b| {
                b.toml(
                    "Cargo.toml",
                    r#"
                    [package]
                    name = "foo"
                    version = "0.1.0"
                    authors = []
                "#,
                );
                b.dir("src", |b| {
                    b.rust("lib.rs", "");
                });
            });
        });
        self.base.run(|fixture| {
            fixture.create_file_tree(&tree);
            fixture.configure_from_temp_project_file("Cargo.toml");
            Self::check(fixture);

            let before_state = workspace_feature_state(fixture, feature_name);
            let tooltip = format!("Toggle feature `{feature_name}`");
            let markers = expect_hook(
                fixture
                    .hooks()
                    .line_markers(fixture.db(), fixture.file_id()),
            );
            let index = markers
                .iter()
                .position(|it| {
                    it.tooltip
                        .as_deref()
                        .is_some_and(|it| it.contains(&tooltip))
                })
                .unwrap_or_else(|| panic!("no line marker with the tooltip `{tooltip}`"));
            expect_hook(fixture.hooks().invoke_line_marker_navigation_handler(
                fixture.db(),
                fixture.file_id(),
                index,
            ));
            let after_state = workspace_feature_state(fixture, feature_name);
            assert_eq!(!before_state, after_state);
        });
    }

    /// `CargoExecutableRunLineMarkerContributorTest.doTest(filePath, text)`: `text` saved as is
    /// to `file_path` in the project directory, then `doTestFromFile`.
    #[track_caller]
    pub fn do_test_from_file(&self, file_path: &str, text: &str) {
        self.base.run(|fixture| {
            fixture.write_file(file_path, text);
            fixture.configure_from_temp_project_file(file_path);
            Self::check(fixture);
        });
    }
}

/// The single workspace package of the single Cargo project.
#[track_caller]
fn single_workspace_package(fixture: &TestFixture) -> Package {
    let cargo_project = single_project(fixture.cargo_projects().service().as_ref());
    let workspace = workspace_or_fail(&cargo_project);
    let mut packages = workspace
        .packages()
        .filter(|it| it.origin() == PackageOrigin::Workspace);
    match (packages.next(), packages.next()) {
        (Some(pkg), None) => pkg,
        _ => panic!("Expected a single workspace package"),
    }
}

/// The state of `feature_name` in the workspace package of the single Cargo project.
#[track_caller]
fn workspace_feature_state(fixture: &TestFixture, feature_name: &str) -> FeatureState {
    single_workspace_package(fixture)
        .feature_state()
        .get(feature_name)
        .copied()
        .unwrap_or_else(|| panic!("Key {feature_name} is missing in the map."))
}

test_base!(
    /// `CargoTomlLineMarkerProviderTestBase`: `LineMarkerTestHelper` on `Cargo.toml`, whose lines
    /// end with `# - tooltip1,tooltip2` for the expected gutter markers.
    CargoTomlLineMarkerProviderTestBase {}
);

impl Default for CargoTomlLineMarkerProviderTestBase {
    fn default() -> Self {
        CargoTomlLineMarkerProviderTestBase::new()
    }
}

impl CargoTomlLineMarkerProviderTestBase {
    pub fn new() -> CargoTomlLineMarkerProviderTestBase {
        CargoTomlLineMarkerProviderTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTestByText(source)`.
    #[track_caller]
    pub fn do_test_by_text(&self, source: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("Cargo.toml", source);
            RsLineMarkerProviderTestBase::check(fixture);
        });
    }

    /// `CargoCrateDocLineMarkerProviderTest.doTest(source, expectedUrls)`: `doTestByText`, then
    /// the URLs the browser is asked to open when the navigation handlers of the markers are
    /// invoked one after another.
    #[track_caller]
    pub fn do_crate_doc_test(&self, source: &str, expected_urls: &[&str]) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("Cargo.toml", source);
            RsLineMarkerProviderTestBase::check(fixture);
            let urls = expect_hook(
                fixture
                    .hooks()
                    .line_marker_browser_urls(fixture.db(), fixture.file_id()),
            );
            let mut last_url: Option<String> = None;
            let mut actual = Vec::new();
            for url in urls {
                if url.is_some() {
                    last_url = url;
                }
                let url = last_url
                    .clone()
                    .expect("the navigation handler of a line marker opened no URL");
                actual.push(url);
            }
            assert_eq!(expected_urls, actual);
        });
    }

    /// `CargoCrateDocLineMarkerProviderTest.doCustomUrlTest(source, docBaseUrl, expectedUrls)`:
    /// `doTest` with `doc_base_url` as the external documentation base URL.
    #[track_caller]
    pub fn do_crate_doc_custom_url_test(
        &self,
        source: &str,
        doc_base_url: &str,
        expected_urls: &[&str],
    ) {
        with_external_documentation_base_url(doc_base_url, || {
            self.do_crate_doc_test(source, expected_urls);
        });
    }
}

test_base!(
    /// `RsInlayTypeHintsTestBase` and the other inlay hint test bases: `<hint text="..."/>`
    /// (or `/*hint text="..."*/`) markers.
    RsInlayHintsTestBase {
        kind: InlayHintKind
    }
);

impl RsInlayHintsTestBase {
    pub fn new(kind: InlayHintKind) -> RsInlayHintsTestBase {
        RsInlayHintsTestBase {
            base: RsTestBase::new(),
            kind,
        }
    }

    /// `checkByText(code)`.
    #[track_caller]
    pub fn check_by_text(&self, code: &str) {
        self.check_hints(code, |fixture| {
            fixture
                .hooks()
                .inlay_hints(fixture.db(), fixture.file_id(), self.kind)
        });
    }

    /// `RsChainMethodTypeHintsProviderTest.doTest(code, showSameConsecutiveTypes)`:
    /// `checkByText(code)` with the chain method hints provider configured.
    #[track_caller]
    pub fn check_chain_method_hints(&self, code: &str, show_same_consecutive_types: bool) {
        self.check_hints(code, |fixture| {
            fixture.hooks().chain_method_hints(
                fixture.db(),
                fixture.file_id(),
                show_same_consecutive_types,
            )
        });
    }

    #[track_caller]
    fn check_hints(
        &self,
        code: &str,
        hints: impl Fn(&mut TestFixture) -> HookResult<Vec<HintMarker>>,
    ) {
        let hint_comment = regex::Regex::new(r"/\*(hint.*?)\*/").expect("invariant: a valid regex");
        let markup = hint_comment
            .replace_all(&trim_indent(code), "<$1/>")
            .into_owned();
        let (text, _) = extract_hints(&markup);
        self.base.run(|fixture| {
            fixture.inline_main(&text);
            let hints = expect_hook(hints(fixture));
            let actual = render_hints(&fixture.file_text(), &hints);
            let (expected_text, expected_hints) = extract_hints(&markup);
            let expected = render_hints(&extract_carets(&expected_text).text, &expected_hints);
            assert_same_lines(&expected, &actual);
        });
    }
}

test_base!(
    /// `RsInlayParameterHintsProviderTest`: parameter name hints written as `/*hint text="..."*/`
    /// inside `fn main`.
    RsInlayParameterHintsTestBase {}
);

impl Default for RsInlayParameterHintsTestBase {
    fn default() -> Self {
        RsInlayParameterHintsTestBase::new()
    }
}

impl RsInlayParameterHintsTestBase {
    pub fn new() -> RsInlayParameterHintsTestBase {
        RsInlayParameterHintsTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `checkByText(code, smart)`: checks the hints of `code` as is and with `fn main` under the
    /// `#[test_proc_macros::attr_as_is]` attribute macro.
    #[track_caller]
    pub fn check_by_text(&self, code: &str, smart: bool) {
        assert!(
            code.contains("fn main() {"),
            "Please use hints inside `fn main` function - needed for testing with attr macros"
        );
        let hint_comment = regex::Regex::new(r"/\*(hint.*?)\*/").expect("invariant: a valid regex");
        let markups = [
            code.to_owned(),
            code.replace("fn main() {", "#[test_proc_macros::attr_as_is] fn main() {"),
        ]
        .map(|code| {
            hint_comment
                .replace_all(&trim_indent(&code), "<$1/>")
                .into_owned()
        });
        self.base.run(|fixture| {
            for markup in &markups {
                let (text, expected_hints) = extract_hints(markup);
                fixture.inline_main(&text);
                let hints = expect_hook(fixture.hooks().parameter_hints(
                    fixture.db(),
                    fixture.file_id(),
                    smart,
                ));
                let actual = render_hints(&fixture.file_text(), &hints);
                let expected = render_hints(&extract_carets(&text).text, &expected_hints);
                assert_same_lines(&expected, &actual);
            }
        });
    }
}

/// The id and group id of `VcsCodeVisionProvider`.
pub const VCS_CODE_VISION_PROVIDER_ID: &str = "vcs.code.vision";

test_base!(
    /// `CodeVisionTestCase`: the code vision entries of a file dumped by `InlayDumpUtil` as block
    /// inlays above the lines of their elements.
    CodeVisionTestCase { slow_usages: bool }
);

impl Default for CodeVisionTestCase {
    fn default() -> Self {
        CodeVisionTestCase::new()
    }
}

impl CodeVisionTestCase {
    pub fn new() -> CodeVisionTestCase {
        CodeVisionTestCase {
            base: RsTestBase::new().test_wrapping(TestWrapping::None),
            slow_usages: false,
        }
    }

    /// Sets the `org.rust.code.vision.usage.slow` registry value.
    pub fn slow_usages(mut self, enabled: bool) -> CodeVisionTestCase {
        self.slow_usages = enabled;
        self
    }

    /// `testProviders(expectedText, fileName, *enabledProviderGroupIds)`: configures `file_name`
    /// with the text of `expected_text` without its inlays and checks the dump of the code vision
    /// entries against it. The Rust providers are on unless the `VcsCodeVisionProvider` group is
    /// the only enabled one (`RsImplementationsCodeVisionTest` enables `rust.inheritors` alone and
    /// expects usages too); the `VcsCodeVisionProvider` has no annotation in tests and only gives
    /// entries, with its preview author info, when its group is enabled. The entries of a line
    /// form one block inlay rendered as `[first   second]`.
    #[track_caller]
    pub fn test_providers(
        &self,
        expected_text: &str,
        file_name: &str,
        enabled_provider_group_ids: &[&str],
    ) {
        let style = InlayDumpStyle::of(expected_text);
        let source = remove_inlays(expected_text, style);
        self.base.run(|fixture| {
            let file = fixture.configure_by_text_named(file_name, &source);
            let mut lenses = Vec::new();
            if enabled_provider_group_ids
                .iter()
                .any(|&it| it != VCS_CODE_VISION_PROVIDER_ID)
            {
                lenses = expect_hook(fixture.hooks().code_vision(
                    fixture.db(),
                    file,
                    self.slow_usages,
                ));
            }
            if enabled_provider_group_ids.contains(&VCS_CODE_VISION_PROVIDER_ID) {
                lenses.extend(expect_hook(
                    fixture.hooks().vcs_code_vision(fixture.db(), file),
                ));
            }
            let text = fixture.file_text();
            let mut lines: Vec<(TextSize, Vec<String>)> = Vec::new();
            for lens in lenses {
                let start = usize::from(lens.range.start());
                let line_start =
                    TextSize::from(text[..start].rfind('\n').map_or(0, |it| it + 1) as u32);
                match lines.iter_mut().find(|(offset, _)| *offset == line_start) {
                    Some((_, entries)) => entries.push(lens.text),
                    None => lines.push((line_start, vec![lens.text])),
                }
            }
            let inlays: Vec<InlayDumpEntry> = lines
                .into_iter()
                .map(|(offset, entries)| InlayDumpEntry {
                    offset,
                    block: true,
                    content: format!("[{}]", entries.join("   ")),
                })
                .collect();
            assert_same_lines(expected_text, &dump_inlays(&text, &inlays, style));
        });
    }
}

test_base!(
    /// `RsFoldingBuilderTest`: `<fold text='...'>` markup.
    RsFoldingTestBase {}
);

impl Default for RsFoldingTestBase {
    fn default() -> Self {
        RsFoldingTestBase::new()
    }
}

impl RsFoldingTestBase {
    pub fn new() -> RsFoldingTestBase {
        RsFoldingTestBase {
            base: RsTestBase::new(),
        }
    }

    /// Checks the folding of `markup`, `myFixture.testFolding`: the markup of the folding
    /// regions of its text, without their collapse state, is `markup` verbatim.
    #[track_caller]
    pub fn check_by_text(&self, markup: &str) {
        let (text, _) = extract_folds(markup);
        self.base.run(|fixture| {
            fixture.configure_by_text_named("main.rs", &text);
            let regions = expect_hook(
                fixture
                    .hooks()
                    .folding_regions(fixture.db(), fixture.file_id()),
            );
            let folds: Vec<FoldMarker> = regions
                .into_iter()
                .map(|it| FoldMarker {
                    range: it.range,
                    placeholder: it.placeholder_text,
                    collapsed_by_default: false,
                })
                .collect();
            assert_same_lines(markup, &render_folds(&fixture.file_text(), &folds));
        });
    }

    /// `doTest()` with the golden file `<name>.rs`.
    #[track_caller]
    pub fn do_test(&self, test_name: &str) {
        let case = GoldenDir::new(dirs::FOLDING).case(test_name);
        self.check_by_text(&case.load("rs"));
    }
}

test_base!(
    /// `RsStructureViewTestBase`.
    RsStructureViewTestBase {}
);

impl Default for RsStructureViewTestBase {
    fn default() -> Self {
        RsStructureViewTestBase::new()
    }
}

/// `PlatformTestUtil.print(tree)`: one `-name` line per node, indented by depth.
pub fn print_structure(root_name: &str, children: &[StructureViewElement]) -> String {
    fn go(element: &StructureViewElement, depth: usize, out: &mut String) {
        let _ = write!(out, "{}-{}", " ".repeat(depth), element.presentable_text);
        if let Some(location) = &element.location_string {
            let _ = write!(out, " {location}");
        }
        out.push('\n');
        for child in &element.children {
            go(child, depth + 1, out);
        }
    }
    let mut out = format!("-{root_name}\n");
    for child in children {
        go(child, 1, &mut out);
    }
    out
}

impl RsStructureViewTestBase {
    pub fn new() -> RsStructureViewTestBase {
        RsStructureViewTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, expected)`.
    #[track_caller]
    pub fn do_test(&self, code: &str, expected: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("main.rs", &trim_indent(code));
            let children = expect_hook(
                fixture
                    .hooks()
                    .structure_view(fixture.db(), fixture.file_id()),
            );
            assert_same_lines(
                trim_indent(expected).trim_end(),
                print_structure("main.rs", &children).trim_end(),
            );
        });
    }
}

test_base!(
    /// `RsHighlightExitPointsHandlerFactoryTest` and `RsHighlightAwaitHandlerFactoryTest`: the
    /// texts `HighlightUsagesHandler.invoke` highlights for the caret.
    RsHighlightUsagesTestBase {}
);

impl Default for RsHighlightUsagesTestBase {
    fn default() -> Self {
        RsHighlightUsagesTestBase::new()
    }
}

impl RsHighlightUsagesTestBase {
    pub fn new() -> RsHighlightUsagesTestBase {
        RsHighlightUsagesTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(check, *usages)`: the highlighted texts are `usages`, in any order.
    #[track_caller]
    pub fn do_test(&self, code: &str, usages: &[&str]) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let ranges = expect_hook(
                fixture
                    .hooks()
                    .highlight_usages(fixture.db(), fixture.editor()),
            );
            let text = fixture.file_text();
            let actual: Vec<&str> = ranges.iter().map(|range| &text[*range]).collect();
            assert_same_elements(&actual, usages);
        });
    }

    /// `RsHighlightAwaitHandlerFactoryTest.doTest(check, *lines)`: every highlighted text is
    /// `await`, and the (zero-based) lines of the leaves at the highlight starts are `lines`, in
    /// any order.
    #[track_caller]
    pub fn do_await_test(&self, code: &str, lines: &[usize]) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let (db, file) = (fixture.db(), fixture.file_id());
            let ranges = expect_hook(fixture.hooks().highlight_usages(db, fixture.editor()));
            let text = fixture.file_text();
            let root = db.rust_syntax(file).expect("a Rust file");
            let actual: Vec<String> = ranges
                .iter()
                .map(|range| {
                    let leaf = root
                        .token_at_offset(range.start())
                        .right_biased()
                        .expect("an element at the highlight start");
                    let line = text[..usize::from(leaf.text_range().start())]
                        .matches('\n')
                        .count();
                    format!("({line}, {})", &text[*range])
                })
                .collect();
            let expected: Vec<String> = lines
                .iter()
                .map(|line| format!("({line}, await)"))
                .collect();
            assert_same_elements(&actual, &expected);
        });
    }
}

test_base!(
    /// `TodoItemsTestCase`: the TODO items highlighted in a file, marked with `[` and `]`.
    TodoItemsTestCase {}
);

impl Default for TodoItemsTestCase {
    fn default() -> Self {
        TodoItemsTestCase::new()
    }
}

impl TodoItemsTestCase {
    pub fn new() -> TodoItemsTestCase {
        TodoItemsTestCase {
            base: RsTestBase::new(),
        }
    }

    /// `testTodos(text)`: the highlighted TODO ranges of `Foo.<extension>` with the text of
    /// `markup` are the ranges between `[` and `]`, main and continuation lines alike.
    #[track_caller]
    pub fn test_todos(&self, markup: &str, extension: &str) {
        let (text, expected) = extract_todo_ranges(markup);
        self.base.run(|fixture| {
            fixture.configure_by_text_named(&format!("Foo.{extension}"), &text);
            let items = expect_hook(fixture.hooks().todo_items(fixture.db(), fixture.file_id()));
            let mut actual: Vec<TextRange> = items
                .into_iter()
                .flat_map(|item| std::iter::once(item.range).chain(item.additional_ranges))
                .collect();
            actual.sort();
            let text = fixture.file_text();
            assert_same_lines(
                &render_todo_ranges(&text, &expected),
                &render_todo_ranges(&text, &actual),
            );
            assert_eq!(expected, actual, "unexpected TODO ranges");
        });
    }
}

/// The text of `markup` without the `[` and `]` markers and the sorted ranges they enclose.
#[track_caller]
fn extract_todo_ranges(markup: &str) -> (String, Vec<TextRange>) {
    let mut text = String::with_capacity(markup.len());
    let mut ranges = Vec::new();
    let mut start = None;
    for c in markup.chars() {
        match c {
            '[' => start = Some(TextSize::of(&text)),
            ']' => {
                let start = start.take().expect("a `]` without a `[`");
                ranges.push(TextRange::new(start, TextSize::of(&text)));
            }
            _ => text.push(c),
        }
    }
    assert!(start.is_none(), "a `[` without a `]`");
    ranges.sort();
    (text, ranges)
}

/// `text` with every range of `ranges` enclosed in `[` and `]`.
fn render_todo_ranges(text: &str, ranges: &[TextRange]) -> String {
    let mut marks: Vec<(TextSize, u8, char)> = Vec::with_capacity(ranges.len() * 2);
    for range in ranges {
        let close_order = if range.is_empty() { 2 } else { 0 };
        marks.push((range.start(), 1, '['));
        marks.push((range.end(), close_order, ']'));
    }
    marks.sort();
    let mut result = String::with_capacity(text.len() + marks.len());
    let mut last = 0;
    for (offset, _, mark) in marks {
        let offset = usize::from(offset).min(text.len());
        result.push_str(&text[last..offset]);
        result.push(mark);
        last = offset;
    }
    result.push_str(&text[last..]);
    result
}

/// `RsDocumentationProviderTest.hideSpecificStyles`.
fn hide_specific_styles(text: &str) -> String {
    static STYLE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"style=".*?""#).expect("invariant: a valid regex"));
    STYLE.replace_all(text, r#"style="...""#).into_owned()
}

test_base!(
    /// `RsDocumentationProviderTest`: quick documentation and navigation info at the caret.
    RsDocumentationTestBase {}
);

impl Default for RsDocumentationTestBase {
    fn default() -> Self {
        RsDocumentationTestBase::new()
    }
}

impl RsDocumentationTestBase {
    pub fn new() -> RsDocumentationTestBase {
        RsDocumentationTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `findElementAndOffsetInEditor()`: the element is looked up at the `//^` marker.
    #[track_caller]
    fn move_caret_to_marker(fixture: &mut TestFixture) {
        let offset = fixture.find_marker("^").offset;
        fixture.editor_mut().move_caret_to_offset(offset);
    }

    /// `doTest(code, expected)` of quick documentation: `None` expects no documentation.
    #[track_caller]
    pub fn do_test(&self, code: &str, expected: Option<&str>) {
        self.base.run(|fixture| {
            fixture.configure_by_text(code);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .documentation(fixture.db(), fixture.editor()),
            );
            assert_eq!(
                actual.map(|it| it.trim().to_owned()),
                expected.map(|it| trim_indent(it).trim().to_owned())
            );
        });
    }

    /// `doTestRegex(code, expected)` of quick documentation: the trimmed documentation matches
    /// the multiline, dot-matches-all regex `expected` entirely.
    #[track_caller]
    pub fn do_test_regex(&self, code: &str, expected: &str) {
        let expected = regex::Regex::new(&format!(r"\A(?ms:{})\z", trim_indent(expected)))
            .unwrap_or_else(|error| panic!("invalid regex `{expected}`: {error}"));
        self.base.run(|fixture| {
            fixture.configure_by_text(code);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .documentation(fixture.db(), fixture.editor()),
            )
            .expect("Expected not null result");
            let actual = actual.trim();
            assert!(
                expected.is_match(actual),
                "`{actual}` doesn't match `{expected}`"
            );
        });
    }

    /// `RsCodeHighlightingInQuickDocumentationTest.doTest(code, expected)`: the quick
    /// documentation of the element at `//^` with inline styles hidden.
    #[track_caller]
    pub fn do_highlighted_test(&self, code: &str, expected: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text(code);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .documentation(fixture.db(), fixture.editor()),
            )
            .expect("Expected not null result");
            let actual = hide_specific_styles(&actual);
            assert_same_lines(&trim_indent(expected), actual.trim());
        });
    }

    /// `RsRenderedDocumentationTest.doTest(code, expected)`: the rendered doc comments of the
    /// element at `//^`, with inline styles hidden. `None` expects no rendered documentation.
    #[track_caller]
    pub fn do_rendered_test(&self, code: &str, expected: Option<&str>) {
        self.base.run(|fixture| {
            fixture.configure_by_text(code);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .rendered_documentation(fixture.db(), fixture.editor()),
            )
            .map(|it| hide_specific_styles(&it).trim().to_owned());
            match (expected, actual) {
                (None, actual) => {
                    assert!(actual.is_none(), "Expected null, got `{}`", actual.unwrap())
                }
                (Some(_), None) => panic!("Expected not null result"),
                (Some(expected), Some(actual)) => {
                    assert_same_lines(&trim_indent(expected), &actual)
                }
            }
        });
    }

    /// `doUrlTestByText(text, expectedUrl)`: the external documentation URLs of the element at
    /// `//^` are exactly `expected_url`, or none for `None`.
    #[track_caller]
    pub fn do_url_test_by_text(&self, text: &str, expected_url: Option<&str>) {
        self.do_url_test(expected_url, |fixture| {
            fixture.configure_by_text(text);
        });
    }

    /// `doUrlTestByFileTree(text, expectedUrl)`.
    #[track_caller]
    pub fn do_url_test_by_file_tree(&self, text: &str, expected_url: Option<&str>) {
        self.do_url_test(expected_url, |fixture| {
            fixture.configure_by_file_tree(text);
        });
    }

    /// `RsExternalDocUrlTest.doCustomUrlTestByFileTree(text, docBaseUrl, expectedUrl)`:
    /// `doUrlTestByFileTree` with `doc_base_url` as the external documentation base URL.
    #[track_caller]
    pub fn do_custom_url_test_by_file_tree(
        &self,
        text: &str,
        doc_base_url: &str,
        expected_url: &str,
    ) {
        with_external_documentation_base_url(doc_base_url, || {
            self.do_url_test_by_file_tree(text, Some(expected_url));
        });
    }

    #[track_caller]
    fn do_url_test(&self, expected_url: Option<&str>, configure: impl Fn(&mut TestFixture)) {
        self.base.run(|fixture| {
            configure(fixture);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .documentation_urls(fixture.db(), fixture.editor()),
            );
            let expected: Vec<String> = expected_url.into_iter().map(str::to_owned).collect();
            assert_eq!(actual, expected);
        });
    }

    /// `RsQuickNavigationInfoTest.doTest(code, expected)`.
    #[track_caller]
    pub fn do_quick_navigation_test(&self, code: &str, expected: &str) {
        self.base.run(|fixture| {
            fixture.configure_by_text(code);
            Self::move_caret_to_marker(fixture);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .quick_navigation_info(fixture.db(), fixture.editor()),
            );
            assert_eq!(
                actual.as_deref().map(str::trim),
                Some(trim_indent(expected).trim())
            );
        });
    }
}

test_base!(
    /// `RsResolveLinkTest`: documentation links resolved in the context of a named element.
    RsResolveLinkTestBase {}
);

impl Default for RsResolveLinkTestBase {
    fn default() -> Self {
        RsResolveLinkTestBase::new()
    }
}

impl RsResolveLinkTestBase {
    pub fn new() -> RsResolveLinkTestBase {
        RsResolveLinkTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, link)`: `link`, resolved in the context of the named element at `//^`,
    /// refers to the named element at `//X`.
    #[track_caller]
    pub fn do_test(&self, code: &str, link: &str) {
        self.base.run(|fixture| {
            fixture.inline_file(code, "lib.rs");
            let follow_macro_expansions = fixture.config().follow_macro_expansions;
            let named_element_at = |marker: &str| {
                let marker = fixture.find_marker(marker);
                assert!(marker.data.is_empty(), "Did not expect marker data");
                let element = expect_hook(fixture.hooks().named_element_at(
                    fixture.db(),
                    fixture.file_id(),
                    marker.offset,
                    follow_macro_expansions,
                ));
                (marker.offset, element)
            };
            let (context_offset, context) = named_element_at("^");
            assert!(context.is_some(), "No named element at the `//^` marker");
            let (_, expected) = named_element_at("X");
            let expected = expected.expect("No named element at the `//X` marker");
            let actual = expect_hook(fixture.hooks().documentation_element_for_link(
                fixture.db(),
                fixture.file_id(),
                context_offset,
                link,
                follow_macro_expansions,
            ));
            assert_eq!(actual, Some(expected));
        });
    }
}

test_base!(
    /// `RsStdlibResolveLinkTest`: documentation links resolved to files of the standard library.
    RsStdlibResolveLinkTestBase {}
);

impl Default for RsStdlibResolveLinkTestBase {
    fn default() -> Self {
        RsStdlibResolveLinkTestBase::new()
    }
}

impl RsStdlibResolveLinkTestBase {
    /// The code of tests that don't need a particular context: links are resolved in the
    /// context of `Foo`.
    pub const DEFAULT_TEXT: &'static str = "
            struct Foo;
                  //^
        ";

    pub fn new() -> RsStdlibResolveLinkTestBase {
        RsStdlibResolveLinkTestBase {
            base: RsTestBase::new().descriptor(ProjectDescriptor::WithStdlib),
        }
    }

    /// `doTest(link, expectedPaths, code, psiClass)`: `link`, resolved in the context of the
    /// `context` element at `//^`, refers to an element of a file whose path ends with one of
    /// the `|`-separated `...suffix` paths of `expected_paths`.
    #[track_caller]
    pub fn do_test(&self, link: &str, expected_paths: &str, code: &str, context: DocLinkContext) {
        let paths: Vec<&str> = expected_paths.split('|').collect();
        let suffixes: Vec<&str> = paths
            .iter()
            .map(|path| {
                path.strip_prefix("...").unwrap_or_else(|| {
                    panic!("Expected path should start with '...', but '{path}' was found")
                })
            })
            .collect();
        self.base.run(|fixture| {
            fixture.inline_file(code, "main.rs");
            let marker = fixture.find_marker("^");
            assert!(marker.data.is_empty(), "Did not expect marker data");
            let actual = expect_hook(fixture.hooks().documentation_link_target_file(
                fixture.db(),
                fixture.file_id(),
                marker.offset,
                context,
                link,
                fixture.config().follow_macro_expansions,
            ))
            .unwrap_or_else(|| panic!("Failed to resolve link {link}"));
            if !suffixes.iter().any(|it| actual.as_str().ends_with(it)) {
                match paths.as_slice() {
                    [path] => panic!("Should resolve to {path}, was {actual} instead"),
                    _ => panic!(
                        "Should resolve to one of [{}], was {actual} instead",
                        paths.join(", ")
                    ),
                }
            }
        });
    }
}

test_base!(
    /// `RsQuickDefinitionTest`: the definition shown by `ShowImplementationsAction` at the
    /// caret.
    RsQuickDefinitionTestBase {}
);

impl Default for RsQuickDefinitionTestBase {
    fn default() -> Self {
        RsQuickDefinitionTestBase::new()
    }
}

impl RsQuickDefinitionTestBase {
    pub fn new() -> RsQuickDefinitionTestBase {
        RsQuickDefinitionTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doTest(code, expectedRaw)`: the text of the first element of the implementation view
    /// is `expectedRaw` without its leading and trailing blank lines.
    #[track_caller]
    pub fn do_test(&self, code: &str, expected_raw: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let actual = expect_hook(
                fixture
                    .hooks()
                    .implementation_view_text(fixture.db(), fixture.editor()),
            )
            .expect("The implementation view shows no elements");
            let lines = kotlin_lines(expected_raw);
            let is_blank = |line: &&str| line.trim().is_empty();
            let first = lines
                .iter()
                .position(|it| !is_blank(it))
                .unwrap_or(lines.len());
            let last = lines
                .iter()
                .rposition(|it| !is_blank(it))
                .map_or(first, |it| it + 1);
            let expected = lines[first..last].join("\n");
            assert_eq!(expected, actual);
        });
    }
}

test_base!(
    /// `RsParameterInfoHandlerTestBase`: the parameter info shown at the caret.
    RsParameterInfoHandlerTestBase {
        handler: ParameterInfoHandlerKind
    }
);

impl RsParameterInfoHandlerTestBase {
    pub fn new(handler: ParameterInfoHandlerKind) -> RsParameterInfoHandlerTestBase {
        RsParameterInfoHandlerTestBase {
            base: RsTestBase::new(),
            handler,
        }
    }

    /// `checkByText(code, *hintWithIndex)`: the rendered items of the parameter info at the
    /// caret with the current parameter index (`-1` for none); an empty list or an empty first
    /// hint expects no parameter info.
    #[track_caller]
    pub fn check_by_text(&self, code: &str, hint_with_index: &[(&str, i64)]) {
        self.base.run(|fixture| {
            fixture.configure_by_text_named("main.rs", code);
            let info = expect_hook(fixture.hooks().parameter_info(
                fixture.db(),
                fixture.editor(),
                self.handler,
            ));
            if hint_with_index
                .first()
                .is_some_and(|(hint, _)| !hint.is_empty())
            {
                let info = info.expect("Hint not found");
                assert!(!info.items.is_empty(), "Parameters are empty");
                assert_eq!(hint_with_index.len(), info.items.len());
                let index = info.current_parameter.map_or(-1, |it| {
                    i64::try_from(it).expect("invariant: a small index")
                });
                for ((hint, expected_index), item) in hint_with_index.iter().zip(&info.items) {
                    assert_eq!(*hint, item.text);
                    assert_eq!(*expected_index, index);
                }
            } else if info.is_some() {
                panic!("Unexpected hint found");
            }
        });
    }
}

test_base!(
    /// `MirBuildTest`: the MIR of `main` compared with `.mir` golden files.
    MirBuildTestBase {}
);

impl Default for MirBuildTestBase {
    fn default() -> Self {
        MirBuildTestBase::new()
    }
}

impl MirBuildTestBase {
    pub fn new() -> MirBuildTestBase {
        MirBuildTestBase {
            base: RsTestBase::new().descriptor(ProjectDescriptor::WithStdlib),
        }
    }

    /// `doTest()` of the test `test_name`.
    #[track_caller]
    pub fn do_test(&self, test_name: &str) {
        let case = GoldenDir::new(dirs::MIR).case(test_name);
        let code = case.load("rs");
        self.base.run(|fixture| {
            fixture.inline_main(code.trim());
            let mir = expect_hook(fixture.hooks().mir_dump(
                fixture.db(),
                fixture.file_id(),
                "main",
            ));
            case.assert_matches("mir", &mir);
        });
    }

    /// `test(code, mir)`.
    #[track_caller]
    pub fn check(&self, code: &str, expected: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let mir = expect_hook(fixture.hooks().mir_dump(
                fixture.db(),
                fixture.file_id(),
                "main",
            ));
            assert_same_lines(expected, &mir);
        });
    }
}

test_base!(
    /// `MirDataflowTestBase`: the MIR of `main` annotated with the fixpoint of a dataflow
    /// analysis.
    MirDataflowTestBase {
        analysis: MirDataflowAnalysis,
    }
);

impl MirDataflowTestBase {
    pub fn new(analysis: MirDataflowAnalysis) -> MirDataflowTestBase {
        MirDataflowTestBase {
            base: RsTestBase::new(),
            analysis,
        }
    }

    /// `doTest(code, mir)`.
    #[track_caller]
    pub fn do_test(&self, code: &str, mir: &str) {
        self.base.run(|fixture| {
            fixture.inline_main(code);
            let actual = expect_hook(fixture.hooks().mir_dataflow_dump(
                fixture.db(),
                fixture.file_id(),
                "main",
                self.analysis,
            ));
            let expected = trim_indent(mir);
            assert!(
                actual == expected,
                "expected:\n{expected}\nactual:\n{actual}"
            );
        });
    }
}

test_base!(
    /// `RunConfigurationProducerTestBase`: the configurations produced at the caret compared
    /// with `.xml` golden files.
    RunConfigurationProducerTestBase {}
);

impl Default for RunConfigurationProducerTestBase {
    fn default() -> Self {
        RunConfigurationProducerTestBase::new()
    }
}

impl RunConfigurationProducerTestBase {
    pub fn new() -> RunConfigurationProducerTestBase {
        RunConfigurationProducerTestBase {
            base: RsTestBase::new(),
        }
    }

    /// Creates `tree`, opens the file with the caret and compares the produced configurations
    /// with `<test name>.xml`.
    #[track_caller]
    pub fn check_on_element(&self, test_name: &str, tree: &FileTree) {
        let case = GoldenDir::new(dirs::RUN_CONFIGURATION_PRODUCERS).case(test_name);
        self.base.run(|fixture| {
            fixture.create_and_open_file_with_caret_marker(tree);
            let xml = expect_hook(
                fixture
                    .hooks()
                    .run_configurations(fixture.db(), fixture.editor()),
            );
            case.assert_matches("xml", &xml);
        });
    }
}

test_base!(
    /// `CargoTomlTestBase` and its subclasses: `Cargo.toml` completion and highlighting.
    CargoTomlTestBase {
        request: HighlightRequest
    }
);

impl Default for CargoTomlTestBase {
    fn default() -> Self {
        CargoTomlTestBase::new()
    }
}

impl CargoTomlTestBase {
    pub fn new() -> CargoTomlTestBase {
        CargoTomlTestBase {
            base: RsTestBase::new(),
            request: HighlightRequest::default(),
        }
    }

    pub fn with_inspection(inspection: &str) -> CargoTomlTestBase {
        CargoTomlTestBase {
            base: RsTestBase::new(),
            request: HighlightRequest {
                inspections: vec![SmolStr::new(inspection)],
                ..HighlightRequest::default()
            },
        }
    }

    fn completion(&self) -> RsCompletionTestBase {
        RsCompletionTestBase {
            base: self.base.clone(),
            file_name: "Cargo.toml".to_owned(),
        }
    }

    /// `doSingleCompletion(before, after)` in `Cargo.toml`.
    #[track_caller]
    pub fn do_single_completion(&self, before: &str, after: &str) {
        self.completion().do_single_completion(before, after);
    }

    /// `checkContainsCompletion(variants, code)` in `Cargo.toml`.
    #[track_caller]
    pub fn check_contains_completion(&self, variants: &[&str], code: &str) {
        self.completion().check_contains_completion(variants, code);
    }

    #[track_caller]
    pub fn check_no_completion(&self, code: &str) {
        self.completion().check_no_completion(code);
    }

    /// `completionFixture.checkCompletion(lookupString, before, after, completionChar)` in
    /// `Cargo.toml`.
    #[track_caller]
    pub fn check_completion(
        &self,
        lookup_string: &str,
        before: &str,
        after: &str,
        completion_char: char,
    ) {
        self.completion()
            .check_completion(lookup_string, before, after, completion_char);
    }

    /// `doSingleCompletionByFileTree(fileTree, after)` with the caret in a `Cargo.toml`.
    #[track_caller]
    pub fn do_single_completion_by_tree(&self, tree: &FileTree, after: &str) {
        self.completion()
            .do_single_completion_by_tree(tree, after, true);
    }

    /// `checkNotContainsCompletion(variants, code)` in `Cargo.toml`.
    #[track_caller]
    pub fn check_not_contains_completion(&self, variants: &[&str], code: &str) {
        self.completion()
            .check_not_contains_completion(variants, code);
    }

    /// `doFirstCompletion(before, after)` in `Cargo.toml`.
    #[track_caller]
    pub fn do_first_completion(&self, before: &str, after: &str) {
        self.completion().do_first_completion(before, after);
    }

    fn annotation(&self) -> RsAnnotationTestBase {
        RsAnnotationTestBase {
            base: self.base.clone(),
            request: self.request.clone(),
            extra_tags: Vec::new(),
        }
    }

    /// Configures `Cargo.toml` with `text` (markup with highlighting tags) and returns the
    /// expected markup.
    fn configure_highlighting(
        annotation: &RsAnnotationTestBase,
        fixture: &mut TestFixture,
        text: &str,
    ) -> HighlightMarkup {
        let tags = annotation.tags();
        let markup = parse_highlighting(&trim_indent(text), &tags);
        fixture.configure_by_text_named("Cargo.toml", &markup.text);
        parse_highlighting(&extract_carets(&trim_indent(text)).text, &tags)
    }

    /// `checkByText(text)` of a `Cargo.toml` inspection.
    #[track_caller]
    pub fn check_by_text(&self, text: &str, flags: HighlightFlags) {
        let annotation = self.annotation();
        RsAnnotationTestBase::check_warning_flags(text, flags);
        self.base.run(|fixture| {
            let expected = Self::configure_highlighting(&annotation, fixture, text);
            annotation.check_highlighting(fixture, &expected, flags);
        });
    }

    /// `checkFixByText(fixName, before, after)` of a `Cargo.toml` inspection: checks the
    /// highlighting of `before`, applies the fix and compares the result with `after`.
    #[track_caller]
    pub fn check_fix_by_text(
        &self,
        fix_name: &str,
        before: &str,
        after: &str,
        flags: HighlightFlags,
    ) {
        let annotation = self.annotation();
        RsAnnotationTestBase::check_warning_flags(before, flags);
        self.base.run(|fixture| {
            let expected = Self::configure_highlighting(&annotation, fixture, before);
            annotation.check_highlighting(fixture, &expected, flags);
            RsAnnotationTestBase::apply_fix(fixture, &annotation.request(fixture), fix_name);
            fixture.check_result(&replace_caret_marker(&trim_indent(after)));
        });
    }

    /// The reference at `#^` resolves to an element in `expected_file`.
    #[track_caller]
    pub fn check_resolve(&self, code: &str, expected_file: &str) {
        let tree = file_tree_from_text(code);
        self.base.run(|fixture| {
            fixture.create_and_open_file_with_caret_marker(&tree);
            let marker = fixture.find_marker("^");
            let element = checked_resolve(fixture, marker.offset, "");
            if let Err(message) = check_resolved_file(fixture, &element.file, expected_file) {
                panic!("{message}");
            }
        });
    }
}

test_base!(
    /// `RsConvertJsonToStructCopyPasteTest`: pastes JSON and checks the converted structs.
    RsConvertJsonToStructCopyPasteTestBase {}
);

impl Default for RsConvertJsonToStructCopyPasteTestBase {
    fn default() -> Self {
        RsConvertJsonToStructCopyPasteTestBase::new()
    }
}

impl RsConvertJsonToStructCopyPasteTestBase {
    pub fn new() -> RsConvertJsonToStructCopyPasteTestBase {
        RsConvertJsonToStructCopyPasteTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doCopyPasteTest(before, after, toPaste, hasSerde)`.
    #[track_caller]
    pub fn do_copy_paste_test(&self, before: &str, after: &str, to_paste: &str, has_serde: bool) {
        self.do_test(before, after, to_paste, has_serde, |_| {});
    }

    /// `doCopyPasteTestWithLiveTemplate(before, after, toPaste, toType, hasSerde)`: types
    /// `to_type` into the template started by the paste, which must finish it.
    #[track_caller]
    pub fn do_copy_paste_test_with_live_template(
        &self,
        before: &str,
        after: &str,
        to_paste: &str,
        to_type: &str,
        has_serde: bool,
    ) {
        self.do_test(before, after, to_paste, has_serde, |fixture| {
            assert!(
                fixture.editor().template_state().is_some(),
                "no template is running after the paste"
            );
            let hooks = fixture.hooks().clone();
            fixture.with_editor(|db, editor| expect_hook(hooks.type_text(db, editor, to_type)));
            assert!(
                fixture.editor().template_state().is_none(),
                "the template is still running after typing {to_type:?}"
            );
        });
    }

    #[track_caller]
    fn do_test(
        &self,
        before: &str,
        after: &str,
        to_paste: &str,
        has_serde: bool,
        action: impl Fn(&mut TestFixture),
    ) {
        let before = file_tree_from_text(before);
        let after = file_tree_from_text(after);
        self.base.run(|fixture| {
            let project = fixture.create_file_tree(&before);
            let contents = Transferable::new(Some(to_paste.to_owned()));
            fixture.configure_from_temp_project_file(project.file_with_caret());
            convert_json_with_serde_present(has_serde, || {
                let hooks = fixture.hooks().clone();
                fixture.with_editor(|db, editor| expect_hook(hooks.paste(db, editor, &contents)));
                action(fixture);
            });
            fixture.commit_editor();
            after.assert_equals(fixture.db(), fixture.project_dir());
        });
    }
}

test_base!(
    /// `RsAddImportOnCopyPasteTest`: copies a selection and pastes it at the caret with
    /// `importOnPaste` enabled.
    RsAddImportOnCopyPasteTestBase {}
);

impl Default for RsAddImportOnCopyPasteTestBase {
    fn default() -> Self {
        RsAddImportOnCopyPasteTestBase::new()
    }
}

impl RsAddImportOnCopyPasteTestBase {
    pub fn new() -> RsAddImportOnCopyPasteTestBase {
        RsAddImportOnCopyPasteTestBase {
            base: RsTestBase::new(),
        }
    }

    /// `doCopyPasteTest(before, after)`: copies the `<selection>` of `before` and pastes it at
    /// its caret, then compares the project with `after`.
    #[track_caller]
    pub fn do_copy_paste_test(&self, before: &str, after: &str) {
        let before = file_tree_from_text(before);
        let after = file_tree_from_text(after);
        self.base.run(|fixture| {
            fixture.code_insight_settings().write().import_on_paste = true;
            let project = fixture.create_file_tree(&before);
            let selection_file = project.file_with_selection().to_owned();
            let caret_file = project.file_with_caret().to_owned();
            // Both markers of a file are extracted when it is configured; the editor then keeps
            // the caret at its marker for the paste.
            let caret_in_selection_file = (selection_file == caret_file).then(|| {
                let file_id = fixture
                    .find_file_in_temp_dir(&caret_file)
                    .unwrap_or_else(|| panic!("Can't find `{caret_file}`"));
                let text = fixture.db().file_text(file_id).unwrap_or_default();
                extract_carets(&text)
                    .carets
                    .iter()
                    .find_map(|it| it.caret)
                    .expect("no caret in the file with selection")
            });

            let hooks = fixture.hooks().clone();
            fixture.configure_from_temp_project_file(&selection_file);
            let contents = fixture.with_editor(|db, editor| expect_hook(hooks.copy(db, editor)));

            match caret_in_selection_file {
                Some(offset) => {
                    fixture.remove_secondary_carets();
                    let editor = fixture.editor_mut();
                    editor.remove_selection();
                    editor.move_caret_to_offset(offset);
                }
                None => {
                    fixture.configure_from_temp_project_file(&caret_file);
                }
            }
            fixture.with_editor(|db, editor| expect_hook(hooks.paste(db, editor, &contents)));
            fixture.commit_editor();
            after.assert_equals(fixture.db(), fixture.project_dir());
        });
    }
}

#[cfg(test)]
mod tests {
    use rover_base::text::TextRange;

    use super::*;
    use crate::hooks::UnwiredEngine;
    use crate::util::expect_panic;

    #[test]
    fn cfg_attr_wraps_attribute_with_caret() {
        assert_eq!(
            with_cfg_attr("#[allow(x)]\n#![allo/*caret*/]\nfn foo() {}"),
            "#[allow(x)]\n#![cfg_attr(unix, allo/*caret*/)]\nfn foo() {}"
        );
        assert_eq!(
            with_cfg_attr("#[der/*caret*/]"),
            "#[cfg_attr(unix, der/*caret*/)]"
        );
    }

    #[test]
    fn parsing_and_lexing_bases() {
        RsParsingTestBase::new("complete").check_tree(
            "struct S;",
            "FILE\n  RsStructItemImpl(STRUCT_ITEM)\n    PsiElement(struct)('struct')\n    PsiWhiteSpace(' ')\n    PsiElement(identifier)('S')\n    PsiElement(;)(';')",
        );
        RsLexerTestBase::default().check_tokens("a", "identifier ('a')");
        if GoldenDir::new(dirs::PARSER_COMPLETE).exists() {
            RsParsingTestBase::new("complete").do_complete_test("test fn");
            RsParsingTestBase::new("partial").do_partial_test("test fn");
            RsLexerTestBase::default().do_test("test comments");
        }
    }

    #[test]
    fn unwired_engine_bases_fail_with_hook_errors() {
        let payload = std::panic::catch_unwind(|| {
            RsResolveTestBase::new()
                .base
                .run_with_hooks(std::sync::Arc::new(UnwiredEngine), |_| {});
            RsResolveTestBase::new()
                .check_by_code("fn foo() {}\n //X\nfn main() { foo(); }\n            //^\n")
        })
        .unwrap_err();
        assert_eq!(
            payload.downcast_ref::<crate::hooks::HookError>(),
            Some(&crate::hooks::HookError::Unwired("resolve_at"))
        );
    }

    /// A toy engine: names resolve to the function, struct or binding declaring them,
    /// integer literals have type `i32`, identifiers named `bad` are errors fixed by renaming.
    struct FakeEngine;

    use rover_base::ids::FileId;
    use rover_db::RoverDb;
    use rover_ide::framework::Editor;
    use rover_syntax::generated::SyntaxKind;
    use rover_syntax::ptr::NodeKey;
    use rover_syntax::red::{SyntaxNode, SyntaxToken};

    const DECLARATIONS: [SyntaxKind; 3] = [
        SyntaxKind::FUNCTION,
        SyntaxKind::STRUCT_ITEM,
        SyntaxKind::PAT_BINDING,
    ];

    fn token(db: &RoverDb, file: FileId, offset: TextSize) -> Option<SyntaxToken> {
        db.rust_syntax(file)?.token_at_offset(offset).right_biased()
    }

    fn declaration_name(node: &SyntaxNode) -> Option<String> {
        node.children_with_tokens()
            .filter_map(|it| it.into_token())
            .find(|it| it.kind() == SyntaxKind::IDENTIFIER.raw())
            .map(|it| it.text().to_owned())
    }

    fn is_declaration(node: &SyntaxNode) -> bool {
        DECLARATIONS.iter().any(|it| it.raw() == node.kind())
    }

    impl crate::hooks::TestEngineHooks for FakeEngine {
        fn resolve_at(
            &self,
            db: &RoverDb,
            file: FileId,
            offset: TextSize,
            _follow_macro_expansions: bool,
        ) -> crate::hooks::HookResult<ResolveOutcome> {
            let Some(token) =
                token(db, file, offset).filter(|it| it.kind() == SyntaxKind::IDENTIFIER.raw())
            else {
                return Ok(ResolveOutcome::NoReference);
            };
            let root = db.rust_syntax(file).unwrap();
            let target = root
                .descendants()
                .filter(is_declaration)
                .find(|it| declaration_name(it).as_deref() == Some(token.text()));
            Ok(match target {
                Some(node) => ResolveOutcome::Resolved(ResolvedElement {
                    key: Some(node.node_key()),
                    file: db.file_path(file).unwrap(),
                    package: None,
                    text: node.text(),
                }),
                None => ResolveOutcome::Unresolved,
            })
        }

        fn named_element_at(
            &self,
            db: &RoverDb,
            file: FileId,
            offset: TextSize,
            _follow_macro_expansions: bool,
        ) -> crate::hooks::HookResult<Option<NodeKey>> {
            Ok(token(db, file, offset)
                .and_then(|it| it.parent_ancestors().find(is_declaration))
                .map(|it| it.node_key()))
        }

        fn expr_type_at(
            &self,
            db: &RoverDb,
            file: FileId,
            offset: TextSize,
            _follow_macro_expansions: bool,
        ) -> crate::hooks::HookResult<Option<String>> {
            Ok(token(db, file, offset)
                .filter(|it| it.kind() == SyntaxKind::INTEGER_LITERAL.raw())
                .map(|_| "i32".to_owned()))
        }

        fn inference_errors(
            &self,
            _db: &RoverDb,
            _file: FileId,
        ) -> crate::hooks::HookResult<Vec<String>> {
            Ok(Vec::new())
        }

        fn untypified_expressions(
            &self,
            _db: &RoverDb,
            _file: FileId,
        ) -> crate::hooks::HookResult<Vec<String>> {
            Ok(Vec::new())
        }

        fn highlight(
            &self,
            db: &RoverDb,
            file: FileId,
            _request: &HighlightRequest,
        ) -> crate::hooks::HookResult<Vec<Annotation>> {
            let root = db.rust_syntax(file).unwrap();
            Ok(root
                .descendants_with_tokens()
                .filter_map(|it| it.into_token())
                .filter(|it| it.text() == "bad")
                .map(|it| {
                    Annotation::new(
                        it.text_range(),
                        HighlightSeverity::Error,
                        Some("Bad name".to_owned()),
                    )
                })
                .collect())
        }

        fn available_intentions(
            &self,
            _db: &RoverDb,
            editor: &Editor,
            _request: &HighlightRequest,
        ) -> crate::hooks::HookResult<Vec<String>> {
            let caret = usize::from(editor.caret_offset());
            let around =
                &editor.text()[caret.saturating_sub(3)..(caret + 3).min(editor.text().len())];
            Ok(if around.contains("bad") {
                vec!["Rename to good".to_owned()]
            } else {
                Vec::new()
            })
        }

        fn apply_intention(
            &self,
            _db: &RoverDb,
            editor: &mut Editor,
            _request: &HighlightRequest,
            _name: &str,
        ) -> crate::hooks::HookResult<Option<String>> {
            let start = editor.text().find("bad").unwrap();
            let range = TextRange::at(TextSize::from(start as u32), TextSize::from(3));
            editor.replace_string(range, "good").unwrap();
            Ok(None)
        }
    }

    fn fake() -> std::sync::Arc<dyn crate::hooks::TestEngineHooks> {
        std::sync::Arc::new(FakeEngine)
    }

    #[test]
    fn resolve_base_with_engine() {
        let base = RsResolveTestBase::new().hooks(fake());
        base.check_by_code(
            r#"
            fn foo() {}
             //X
            fn main() {
                foo();
              //^
            }
        "#,
        );
        base.check_by_code(
            "fn main() {
    nope();
  //^ unresolved
}
",
        );
        let message = expect_panic(|| {
            base.check_by_code(
                "fn foo() {}
fn bar() {}
 //X
fn main() {
    foo();
  //^
}
",
            )
        });
        assert!(
            message.starts_with("reference should resolve to"),
            "{message}"
        );
        base.stub_only_resolve(
            r#"
        //- main.rs
            mod foo;
            fn main() {
                bar();
              //^ main.rs
            }
            fn bar() {}
        //- foo.rs
            pub fn baz() {}
        "#,
        );
        let message = expect_panic(|| {
            base.stub_only_resolve(
                "//- main.rs
fn main() {
    bar();
  //^ foo.rs
}
fn bar() {}
//- foo.rs
",
            )
        });
        assert!(message.starts_with("Should resolve to"), "{message}");
    }

    #[test]
    fn typification_base_with_engine() {
        let base = RsTypificationTestBase::new().hooks(fake());
        base.test_expr(
            "fn main() {
    let x = 92;
          //^ i32
}
",
        );
        base.test_expr(
            "fn main() {
    let x = 92;
          //^ u8 | i32
}
",
        );
        let message = expect_panic(|| {
            base.test_expr(
                "fn main() {
    let x = 92;
          //^ u8
}
",
            )
        });
        assert!(
            message.starts_with("Type mismatch. Expected one of [\"u8\"], found: i32"),
            "{message}"
        );
    }

    #[test]
    fn annotation_base_with_engine() {
        let base = RsAnnotationTestBase::with_inspection("RsBadNameInspection").hooks(fake());
        base.check_errors(r#"fn <error descr="Bad name">bad</error>() {}"#);
        base.check_errors(r#"fn /*error descr="Bad name"*/bad/*error**/() {}"#);
        base.check_errors("fn <error>bad</error>() {}");
        let message = expect_panic(|| base.check_errors("fn bad() {}"));
        assert!(message.starts_with("highlighting differs"), "{message}");
        base.check_fix_by_text(
            "Rename to good",
            r#"fn <error descr="Bad name">b/*caret*/ad</error>() {}"#,
            "fn good() {}",
        );
        base.check_fix_is_unavailable("Rename to good", "fn /*caret*/ok() {}");
    }

    #[test]
    fn annotation_markers() {
        let annotation = Annotation::new(
            TextRange::new(TextSize::from(1), TextSize::from(2)),
            HighlightSeverity::Error,
            Some("E".to_owned()),
        );
        assert_eq!(annotation_to_marker(&annotation).tag, "error");
        let mut colored = Annotation::new(
            TextRange::new(TextSize::from(1), TextSize::from(2)),
            HighlightSeverity::Information,
            None,
        );
        colored.text_attributes = Some(RsColor::Function);
        assert_eq!(annotation_to_marker(&colored).tag, "FUNCTION");
    }

    #[test]
    fn line_marker_expectations() {
        let text = "fn a() {} // - Run,Debug\nfn b() {}\nfn c() {} // - Impl\n";
        assert_eq!(
            expected_line_markers(text, "//"),
            vec![
                (0, "Debug".to_owned()),
                (0, "Run".to_owned()),
                (2, "Impl".to_owned())
            ]
        );
    }

    #[test]
    fn structure_print() {
        let leaf = |name: &str, children| StructureViewElement {
            presentable_text: name.to_owned(),
            location_string: None,
            icon: None,
            range: TextRange::empty(TextSize::from(0)),
            navigation_offset: TextSize::from(0),
            is_public: false,
            children,
        };
        let tree = vec![
            leaf("S", vec![leaf("f: i32", Vec::new())]),
            leaf("main()", Vec::new()),
        ];
        assert_eq!(
            print_structure("main.rs", &tree),
            "-main.rs\n -S\n  -f: i32\n -main()\n"
        );
    }

    #[test]
    fn warning_flags_are_checked() {
        let message = expect_panic(|| {
            RsAnnotationTestBase::with_inspection("RsX").check_errors("<warning>a</warning>")
        });
        assert_eq!(message, "Use `checkWarn = true`");
    }
}
