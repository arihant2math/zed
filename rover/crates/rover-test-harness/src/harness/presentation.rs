//! Folding, structure view, usage highlighting and TODO item test bases.

use std::fmt::Write as _;
use std::sync::LazyLock;

use rover_base::text::{TextRange, TextSize};
use rover_ide::framework::StructureViewElement;

use crate::fixture::RsTestBase;
use crate::golden::{GoldenDir, dirs};
use crate::hooks::expect_hook;
use crate::markers::{FoldMarker, extract_folds, render_folds};
use crate::util::{assert_same_elements, assert_same_lines, trim_indent};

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
pub(super) fn hide_specific_styles(text: &str) -> String {
    static STYLE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"style=".*?""#).expect("invariant: a valid regex"));
    STYLE.replace_all(text, r#"style="...""#).into_owned()
}
