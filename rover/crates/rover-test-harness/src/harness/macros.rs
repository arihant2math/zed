//! Macro test bases: macro graphs, macro expansion and procedural macro attributes.

use std::collections::BTreeSet;

use rover_base::openapiext::{Testmark, TestmarkPred};
use rover_base::text::TextRange;
use rover_syntax::generated::SyntaxKind;

use crate::file_tree::file_tree_from_text;
use crate::fixture::{RsTestBase, TestFixture};
use crate::hooks::{ItemWithAttrs, ProcMacroAttributeKind, expect_hook};
use crate::util::{equals_ignore_whitespaces, trim_indent};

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
