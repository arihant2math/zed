//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/injected/RsDoctestLanguageInjector.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_base::openapiext::Testmark;
use rover_base::text::{TextRange, TextSize};
use rover_db::RoverDb;
use rover_syntax::builder::PsiBuilder;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::parser::util::UtilPsiBuilderExt as _;
use rover_syntax::red::{SyntaxNode, TreeOrigin};

use crate::doc::psi::RsDocCodeFence;
use crate::injected::{MultiHostInjector, MultiHostRegistrar};
use crate::psi::element::{PsiNode, RsElement, RsNode};

/// See <https://github.com/rust-lang/rust/blob/5182cc1c/src/librustdoc/html/markdown.rs#L646>
#[allow(dead_code)]
static LANG_SPLIT_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\w-]+").expect("invariant: the pattern is valid"));

#[allow(dead_code)]
const RUST_LANG_ALIASES: &[&str] = &[
    "rust",
    "allow_fail",
    "should_panic",
    "no_run",
    "test_harness",
    // "compile_fail", // don't highlight code that is expected to contain errors
    "edition2015",
    "edition2018",
    "edition2021",
];

#[derive(Debug, Clone, Copy, Default)]
pub struct RsDoctestLanguageInjector;

impl RsDoctestLanguageInjector {
    pub const INJECTED_MAIN_NAME: &'static str = "__main";
}

impl MultiHostInjector for RsDoctestLanguageInjector {
    fn elements_to_inject_in(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::DOC_CODE_FENCE]
    }

    fn get_languages_to_inject(
        &self,
        db: &RoverDb,
        registrar: &mut MultiHostRegistrar,
        context: &PsiNode<RsNode>,
    ) {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum Content {
    DocData { range: TextRange },
    EmptyLine { range: TextRange },
}

/// ~~~text
/// ///.foo
/// ///.---```
/// ///.---let a = 1;
/// ///
/// ///.---let b = a;
/// ///.---```
/// ~~~
///
/// In this snippet, a dot (.) shows `doc_indent` and a `---` shows `fence_indent`.
/// [`DoctestInfo::ranges_for_injection`] include only `let a = 1;\n` and `let b = a;\n`, and
/// [`DoctestInfo::ranges_for_background_highlighting`] include `.---let a = 1;\n`, `\n` and
/// `.---let b = a;`
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DoctestInfo {
    doc_indent: usize,
    fence_indent: usize,
    contents: Vec<Content>,
    pub text: String,
}

impl DoctestInfo {
    pub fn ranges_for_injection(&self) -> Vec<TextRange> {
        let text = self.text.as_str();
        self.contents
            .iter()
            .filter_map(|content| {
                let Content::DocData { range } = content else {
                    return None;
                };
                let start = offset(range.start());
                let end = offset(range.end());
                let add = usize::from(end < text.len());
                let start_offset = shift_forward(text, start, start + self.fence_indent, b" \t");
                (start_offset < end).then(|| text_range(start_offset, end + add))
            })
            .collect()
    }

    pub fn ranges_for_background_highlighting(&self) -> Vec<TextRange> {
        let text_len = self.text.len();
        self.contents
            .iter()
            .map(|content| match content {
                Content::DocData { range } => {
                    let add = usize::from(offset(range.end()) < text_len);
                    text_range(
                        offset(range.start()).saturating_sub(self.doc_indent),
                        offset(range.end()) + add,
                    )
                }
                Content::EmptyLine { range } => *range,
            })
            .collect()
    }

    pub fn from_code_fence(db: &RoverDb, code_fence: &RsDocCodeFence) -> Option<DoctestInfo> {
        todo!()
    }

    pub fn has_unbalanced_code_fences_before(db: &RoverDb, context: &RsDocCodeFence) -> bool {
        todo!()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Testmarks;

impl Testmarks {
    pub const UNBALANCED_CODE_FENCE: Testmark = Testmark::new("UnbalancedCodeFence");
}

pub trait RsDoctestLanguageInjectorRsDocCodeFenceExt {
    fn doctest_info(&self, db: &RoverDb) -> Option<DoctestInfo>;
}

impl RsDoctestLanguageInjectorRsDocCodeFenceExt for RsDocCodeFence {
    fn doctest_info(&self, db: &RoverDb) -> Option<DoctestInfo> {
        DoctestInfo::from_code_fence(db, self)
    }
}

/// Whether the tree with the root `root` is a Rust file injected into a doc code fence.
pub fn is_doctest_injection_tree(root: &SyntaxNode) -> bool {
    matches!(root.origin(), TreeOrigin::Doctest { .. })
}

pub trait RsDoctestLanguageInjectorRsElementExt {
    fn is_doctest_injection(&self, db: &RoverDb) -> bool;

    fn is_inside_injection(&self, db: &RoverDb) -> bool;
}

impl<T: RsElement> RsDoctestLanguageInjectorRsElementExt for T {
    fn is_doctest_injection(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_inside_injection(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

pub trait RsDoctestLanguageInjectorRsFunctionExt {
    /// Checks if this is the synthetic main function generated for doctests.
    fn is_doctest_injected_main(&self, db: &RoverDb) -> bool;
}

impl RsDoctestLanguageInjectorRsFunctionExt for PsiNode<RsFunction> {
    fn is_doctest_injected_main(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

fn offset(size: TextSize) -> usize {
    size.raw() as usize
}

fn text_range(start: usize, end: usize) -> TextRange {
    TextRange::new(TextSize::new(start as u32), TextSize::new(end as u32))
}

/// The first offset in `start..end` of `text` that holds a byte not in `skip`, or `end`.
fn shift_forward(text: &str, start: usize, end: usize, skip: &[u8]) -> usize {
    let end = end.min(text.len());
    let bytes = text.as_bytes();
    let mut index = start;
    while index < end && skip.contains(&bytes[index]) {
        index += 1;
    }
    index
}

#[allow(dead_code)]
fn indices_of_newline(text: &str) -> impl Iterator<Item = usize> + '_ {
    text.match_indices('\n').map(|(index, _)| index)
}

/// An element of a token sequence searched by [`find_token_sequence`].
#[derive(Debug, Clone, Copy)]
enum TokenPattern<'a> {
    Kind(SyntaxKind),
    Identifier(&'a str),
}

fn is_token_eq(builder: &mut PsiBuilder, pattern: TokenPattern<'_>) -> bool {
    match pattern {
        TokenPattern::Kind(kind) => builder.token_type() == Some(kind.raw()),
        TokenPattern::Identifier(text) => {
            builder.token_type() == Some(SyntaxKind::IDENTIFIER.raw())
                && builder.token_text() == Some(text)
        }
    }
}

#[allow(dead_code)]
fn find_token_sequence(builder: &mut PsiBuilder, seq: &[TokenPattern<'_>]) -> bool {
    let Some((&first, rest)) = seq.split_first() else {
        return true;
    };
    while !builder.eof() {
        if is_token_eq(builder, first) {
            let found = builder.probe(|builder| {
                rest.iter().all(|&pattern| {
                    builder.advance_lexer();
                    is_token_eq(builder, pattern)
                })
            });
            if found {
                return true;
            }
        }
        builder.advance_lexer();
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PartitionState {
    Attrs,
    Crates,
    Other,
}

/// See <https://github.com/rust-lang/rust/blob/f688ba608/src/librustdoc/test.rs#L518>
#[allow(dead_code)]
fn partition_source(text: &str, ranges: &[TextRange]) -> (usize, usize) {
    let mut state = PartitionState::Attrs;
    let mut attrs_end_index = 0;
    let mut crates_end_index = 0;

    let mut state_transition = |state: &mut PartitionState, index: usize, new_state| {
        match *state {
            PartitionState::Attrs => {
                attrs_end_index = index;
                crates_end_index = index;
            }
            PartitionState::Crates => crates_end_index = index,
            PartitionState::Other => unreachable!("no transitions from the last state"),
        }
        *state = new_state;
    };

    for (index, range) in ranges.iter().enumerate() {
        let trimmed_line = range.substring(text).trim();
        let is_comment = trimmed_line.starts_with("//") && !trimmed_line.starts_with("///");
        let is_extern_crate = trimmed_line.starts_with("extern crate")
            || trimmed_line.starts_with("#[macro_use] extern crate");

        match state {
            PartitionState::Attrs => {
                let is_crate_attr =
                    trimmed_line.starts_with("#![") || trimmed_line.is_empty() || is_comment;
                if !is_crate_attr {
                    if is_extern_crate {
                        state_transition(&mut state, index, PartitionState::Crates);
                    } else {
                        state_transition(&mut state, index, PartitionState::Other);
                        break;
                    }
                }
            }
            PartitionState::Crates => {
                let is_crate = is_extern_crate || trimmed_line.is_empty() || is_comment;
                if !is_crate {
                    state_transition(&mut state, index, PartitionState::Other);
                    break;
                }
            }
            PartitionState::Other => unreachable!("the loop stops in the last state"),
        }
    }

    (attrs_end_index, crates_end_index)
}
