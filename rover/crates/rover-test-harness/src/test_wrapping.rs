//! Ported from intellij-rust: src/test/kotlin/org/rust/TestWrapping.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/SkipTestWrapping.kt

use std::fmt;

use rover_base::text::{TextRange, TextSize};
use rover_ide::framework::{Editor, RangeMarkerId};
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::parser::parse_file_with_origin;
use rover_syntax::red::{SyntaxNode, SyntaxToken, TreeOrigin};
use rover_syntax::token_type::RS_COMMENTS;

use crate::descriptors::ProjectDescriptor;

/// Runs a test with its code wrapped into an identity attribute macro, to check that features
/// work inside macro expansions too.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum TestWrapping {
    /// No wrapping.
    #[default]
    None,
    /// Adds `#[test_proc_macros::attr_as_is]` to the top level item under the caret.
    AttrMacroAsIsAtCaret,
    /// Adds `#[test_proc_macros::attr_as_is]` to all top level items (or only the one under the
    /// caret, if there is a caret).
    AttrMacroAsIsAllItems,
}

const ATTR_AS_IS: &str = "attr_as_is";
const ATTR_PREFIX: &str = "#[test_proc_macros::";
const CARET_MARKERS: [&str; 3] = ["/*caret*/", "<caret>", "<selection>"];

impl fmt::Display for TestWrapping {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            TestWrapping::None => "no wrapping",
            TestWrapping::AttrMacroAsIsAtCaret | TestWrapping::AttrMacroAsIsAllItems => {
                "wrapped with `#[attr_as_is]` macro"
            }
        })
    }
}

impl TestWrapping {
    /// The Kotlin name of the wrapping, e.g. `ATTR_MACRO_AS_IS_AT_CARET`.
    pub fn name(self) -> &'static str {
        match self {
            TestWrapping::None => "NONE",
            TestWrapping::AttrMacroAsIsAtCaret => "ATTR_MACRO_AS_IS_AT_CARET",
            TestWrapping::AttrMacroAsIsAllItems => "ATTR_MACRO_AS_IS_ALL_ITEMS",
        }
    }

    pub fn from_name(name: &str) -> Option<TestWrapping> {
        let name = name.rsplit('.').next().unwrap_or(name);
        [
            TestWrapping::None,
            TestWrapping::AttrMacroAsIsAtCaret,
            TestWrapping::AttrMacroAsIsAllItems,
        ]
        .into_iter()
        .find(|it| it.name() == name)
    }

    /// The descriptor the wrapped test runs with, `None` if the test must be skipped.
    pub fn wrap_project_descriptor(
        self,
        original: &ProjectDescriptor,
    ) -> Option<ProjectDescriptor> {
        match self {
            TestWrapping::None => Some(original.clone()),
            TestWrapping::AttrMacroAsIsAtCaret | TestWrapping::AttrMacroAsIsAllItems => {
                original.with_proc_macros()
            }
        }
    }

    /// Wraps `code`, returning the wrapped code and how to undo the wrapping.
    #[track_caller]
    pub fn wrap_code(self, code: &str) -> (String, Option<TestUnwrapper>) {
        match self {
            TestWrapping::None => (code.to_owned(), None),
            TestWrapping::AttrMacroAsIsAtCaret => try_wrap_code_at_caret(code, ATTR_AS_IS)
                .unwrap_or_else(|| panic!("No /*caret*/ marker provided")),
            TestWrapping::AttrMacroAsIsAllItems => {
                if let Some(wrapped) = try_wrap_code_at_caret(code, ATTR_AS_IS) {
                    return wrapped;
                }
                wrap_all_items(code, ATTR_AS_IS)
            }
        }
    }
}

/// The kinds implementing `RsAttrProcMacroOwner`.
fn is_attr_proc_macro_owner(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        FUNCTION
            | CONSTANT
            | USE_ITEM
            | EXTERN_CRATE_ITEM
            | MOD_ITEM
            | FOREIGN_MOD_ITEM
            | TRAIT_ALIAS
            | TYPE_ALIAS
            | MACRO
            | MACRO_2
            | MACRO_CALL
            | STRUCT_ITEM
            | ENUM_ITEM
            | TRAIT_ITEM
            | IMPL_ITEM
    )
}

fn kind_of(node: &SyntaxNode) -> Option<SyntaxKind> {
    SyntaxKind::from_raw(node.kind())
}

fn parse(text: &str) -> SyntaxNode {
    parse_file_with_origin(text, TreeOrigin::synthetic()).syntax_node()
}

/// The start of `owner` including the comments right before it,
/// `owner.prevLeafs.takeWhile { it is PsiComment }.lastOrNull() ?: owner`.
fn start_with_leading_comments(owner: &SyntaxNode) -> TextSize {
    let mut start = owner.text_range().start();
    let mut token: Option<SyntaxToken> = owner.first_token().and_then(|it| it.prev_token());
    while let Some(current) = token {
        if !RS_COMMENTS.contains(current.kind()) {
            break;
        }
        start = current.text_range().start();
        token = current.prev_token();
    }
    start
}

fn attribute(macro_name: &str) -> String {
    format!("#[test_proc_macros::{macro_name}]")
}

fn try_wrap_code_at_caret(code: &str, macro_name: &str) -> Option<(String, Option<TestUnwrapper>)> {
    let (marker, caret_offset) = CARET_MARKERS
        .iter()
        .find_map(|marker| code.find(marker).map(|offset| (*marker, offset)))?;
    let without_marker = code.replacen(marker, "", 1);
    let root = parse(&without_marker);
    let token = root
        .token_at_offset(TextSize::from(caret_offset as u32))
        .right_biased();
    let owner = token
        .and_then(|it| it.parent())
        .into_iter()
        .flat_map(|it| it.ancestors())
        .filter(|it| kind_of(it).is_some_and(is_attr_proc_macro_owner))
        .last();
    let Some(owner) = owner else {
        return Some((code.to_owned(), None));
    };
    let start = usize::from(start_with_leading_comments(&owner));
    let mut wrapped = code.to_owned();
    wrapped.insert_str(start, &attribute(macro_name));
    Some((wrapped, Some(TestUnwrapper::new(vec![start]))))
}

/// Whether an item has a `#[lang = "..."]` attribute, `queryAttributes.langAttribute != null`.
fn has_lang_attribute(item: &SyntaxNode) -> bool {
    item.children()
        .filter(|it| kind_of(it) == Some(OUTER_ATTR))
        .any(|attr| {
            let text = attr.text();
            let inner = text
                .trim_start_matches('#')
                .trim_start_matches('[')
                .trim_start();
            inner.starts_with("lang") && inner["lang".len()..].trim_start().starts_with('=')
        })
}

fn wrap_all_items(code: &str, macro_name: &str) -> (String, Option<TestUnwrapper>) {
    let root = parse(code);
    let offsets: Vec<usize> = root
        .children()
        .filter(|it| kind_of(it).is_some_and(is_attr_proc_macro_owner) && !has_lang_attribute(it))
        .map(|it| usize::from(start_with_leading_comments(&it)))
        .collect();
    let insertion = attribute(macro_name);
    let mut wrapped = code.to_owned();
    for (index, offset) in offsets.iter().enumerate() {
        wrapped.insert_str(offset + index * insertion.len(), &insertion);
    }
    let shifted = offsets
        .iter()
        .enumerate()
        .map(|(index, offset)| offset + index * insertion.len())
        .collect();
    (wrapped, Some(TestUnwrapper::new(shifted)))
}

/// Removes the attributes added by [`TestWrapping::wrap_code`] after the test action,
/// `TestUnwrapperImpl` and `MultipleTestUnwrapper`.
#[derive(Debug, Clone)]
pub struct TestUnwrapper {
    offsets: Vec<usize>,
    markers: Vec<RangeMarkerId>,
}

impl TestUnwrapper {
    fn new(offsets: Vec<usize>) -> TestUnwrapper {
        TestUnwrapper {
            offsets,
            markers: Vec::new(),
        }
    }

    /// The offsets of the inserted attributes in the wrapped code.
    pub fn offsets(&self) -> &[usize] {
        &self.offsets
    }

    /// Starts tracking the inserted attributes in `editor`, whose text is the wrapped code
    /// after configuration (with markers removed), so they are found by their text.
    pub fn init(&mut self, editor: &mut Editor) {
        let starts: Vec<usize> = editor
            .text()
            .match_indices(ATTR_PREFIX)
            .map(|(at, _)| at)
            .take(self.offsets.len())
            .collect();
        self.markers = starts
            .into_iter()
            .map(|start| {
                editor.create_range_marker(TextRange::at(
                    TextSize::from(start as u32),
                    TextSize::from(1),
                ))
            })
            .collect();
    }

    /// Deletes the attributes with the whitespace after them.
    pub fn unwrap(&self, editor: &mut Editor) {
        let mut ranges: Vec<TextRange> = self
            .markers
            .iter()
            .filter_map(|&marker| {
                let start = editor.marker_range(marker)?.start();
                let text = &editor.text()[usize::from(start)..];
                let attr_len = text.find(']')? + 1;
                if !text.starts_with(ATTR_PREFIX) {
                    return None;
                }
                let whitespace = text[attr_len..].len() - text[attr_len..].trim_start().len();
                Some(TextRange::at(
                    start,
                    TextSize::from((attr_len + whitespace) as u32),
                ))
            })
            .collect();
        ranges.sort_by_key(|it| std::cmp::Reverse(it.start()));
        for range in ranges {
            editor
                .delete_string(range)
                .expect("invariant: the attribute range is inside the document");
        }
        for &marker in &self.markers {
            editor.dispose_range_marker(marker);
        }
    }
}

#[cfg(test)]
mod tests {
    use rover_base::ids::FileId;

    use super::*;

    #[test]
    fn wrap_at_caret() {
        let code = "fn bar() {}\n/// doc\nfn foo() { /*caret*/ }\n";
        let (wrapped, unwrapper) = TestWrapping::AttrMacroAsIsAtCaret.wrap_code(code);
        assert_eq!(
            wrapped,
            "fn bar() {}\n#[test_proc_macros::attr_as_is]/// doc\nfn foo() { /*caret*/ }\n"
        );
        assert_eq!(unwrapper.unwrap().offsets(), &[12]);
    }

    #[test]
    fn wrap_leading_comment() {
        let code = "// comment\nstruct S;\nimpl S { fn f(&self) { <caret> } }";
        let (wrapped, _) = TestWrapping::AttrMacroAsIsAtCaret.wrap_code(code);
        assert_eq!(
            wrapped,
            "// comment\nstruct S;\n#[test_proc_macros::attr_as_is]impl S { fn f(&self) { <caret> } }"
        );
    }

    #[test]
    fn no_owner_keeps_code() {
        let (wrapped, unwrapper) = TestWrapping::AttrMacroAsIsAtCaret.wrap_code("/*caret*/");
        assert_eq!(wrapped, "/*caret*/");
        assert!(unwrapper.is_none());
    }

    #[test]
    fn wrap_all_items() {
        let code = "#[lang = \"sized\"]\ntrait Sized {}\nfn a() {}\nstruct B;\n";
        let (wrapped, unwrapper) = TestWrapping::AttrMacroAsIsAllItems.wrap_code(code);
        assert_eq!(
            wrapped,
            "#[lang = \"sized\"]\ntrait Sized {}\n#[test_proc_macros::attr_as_is]fn a() {}\n#[test_proc_macros::attr_as_is]struct B;\n"
        );
        let mut unwrapper = unwrapper.unwrap();
        let mut editor = Editor::new(FileId(0), wrapped.clone());
        unwrapper.init(&mut editor);
        editor
            .insert_string(TextSize::from(0), "// edited\n")
            .unwrap();
        unwrapper.unwrap(&mut editor);
        assert_eq!(editor.text(), format!("// edited\n{code}"));
    }

    #[test]
    fn descriptor_and_names() {
        assert_eq!(
            TestWrapping::AttrMacroAsIsAtCaret.wrap_project_descriptor(&ProjectDescriptor::Default),
            Some(ProjectDescriptor::WithProcMacros)
        );
        assert_eq!(
            TestWrapping::AttrMacroAsIsAtCaret
                .wrap_project_descriptor(&ProjectDescriptor::WithProcMacros),
            None
        );
        assert_eq!(
            TestWrapping::from_name("TestWrapping.ATTR_MACRO_AS_IS_ALL_ITEMS"),
            Some(TestWrapping::AttrMacroAsIsAllItems)
        );
        assert_eq!(TestWrapping::None.to_string(), "no wrapping");
    }
}
