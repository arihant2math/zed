//! Completion test bases: lookup elements, completion sorting and code fragment completion.

use std::sync::LazyLock;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};
use rover_ide::framework::{AUTO_INSERT_SELECT_CHAR, RangeMarkerId};
use rover_syntax::generated::SyntaxKind;
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::red::{Direction, SyntaxToken, TreeOrigin};

use super::base::check_by_text_with_live_template;
use crate::file_tree::{FileTree, file_tree_from_text};
use crate::fixture::{RsTestBase, TestFixture};
use crate::golden::psi_class_name;
use crate::hooks::{CompletionOutcome, CompletionVariant, expect_hook};
use crate::markers::{has_caret_marker, replace_caret_marker};
use crate::util::trim_indent;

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
        assert!(
            has_caret_marker(code),
            "Please, add `/*caret*/` or `<caret>` marker to\n{code}"
        );
        fixture.inline_file(&trim_indent(code), &self.file_name);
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
pub(super) fn with_cfg_attr(code: &str) -> String {
    static ATTR_WITH_CARET: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(#!?)\[(.*/\*caret\*/.*)]").expect("invariant: a valid regex")
    });
    ATTR_WITH_CARET
        .replace_all(code, "${1}[cfg_attr(unix, ${2})]")
        .into_owned()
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
