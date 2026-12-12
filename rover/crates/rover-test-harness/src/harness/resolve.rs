//! Name resolution test bases: references at `//^` markers and resolved files.

use rover_base::text::TextSize;
use rover_base::vfs::VfsPath;
use rover_syntax::ptr::NodeKey;

use crate::file_tree::{FileTree, file_tree_from_text};
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::{ResolveOutcome, ResolvedElement, expect_hook};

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
pub(super) fn checked_resolve(
    fixture: &TestFixture,
    offset: TextSize,
    prefix: &str,
) -> ResolvedElement {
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
