//! Typing test bases: typed characters, surrounders, postfix templates, join lines, smart enter and
//! statement movers.

use rover_base::text::TextSize;

use super::annotation::annotation_to_marker;
use super::base::{check_by_file, check_by_text, check_editor_action, check_editor_action_in};
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::expect_hook;
use crate::markers::{
    HighlightCheck, HighlightMarker, has_caret_marker, parse_highlighting, replace_caret_marker,
};
use crate::util::{kotlin_lines, trim_indent};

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
