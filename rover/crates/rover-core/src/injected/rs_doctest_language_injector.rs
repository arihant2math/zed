//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/injected/RsDoctestLanguageInjector.kt

use std::sync::{Arc, LazyLock};

use regex::Regex;
use rover_base::ids::FileId;
use rover_base::openapiext::Testmark;
use rover_base::openapiext::utils::UtilsVirtualFileExt as _;
use rover_base::text::{TextRange, TextSize};
use rover_base::vfs::VirtualFile;
use rover_cargo::project::settings::RustProjectSettingsService;
use rover_cargo::project::workspace::PackageOrigin;
use rover_cargo::util::AutoInjectedCrates;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::builder::PsiBuilder;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsFunction;
use rover_syntax::parser::util::{UtilPsiBuilderExt as _, create_rust_psi_builder};
use rover_syntax::red::{SyntaxNode, TreeOrigin};

use crate::doc::RsDocPipelineRsDocAndAttributeOwnerExt as _;
use crate::doc::psi::impl_::psi::RsDocCodeFenceImpl;
use crate::doc::psi::{RsDocCodeFence, RsDocCodeFenceExt as _, RsDocComment, RsDocCommentExt as _};
use crate::injected::{InjectedLanguage, MultiHostInjector, MultiHostRegistrar};
use crate::psi::element::{PsiElement, PsiNode, RsElement, RsNode};
use crate::psi::ext::{AnyRsDocAndAttributeOwner, RsElementExt as _, RsNamedElement as _};
use crate::psi::rs_file::RsFileBase;

/// See <https://github.com/rust-lang/rust/blob/5182cc1c/src/librustdoc/html/markdown.rs#L646>
static LANG_SPLIT_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[^\w-]+").expect("invariant: the pattern is valid"));

/// A line that consists of an `include!` of a string literal path, e.g. the hidden
/// `# include!("../doctest_setup.rs");` line of a doctest.
static INCLUDE_LINE_REGEX: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"^\s*(?:(?:::)?(?:std|core)::)?include!\s*\(\s*"([^"\\]*)"\s*,?\s*\)\s*;?\s*$"#)
        .expect("invariant: the pattern is valid")
});

/// The maximal depth of nested `include!`s expanded into a doctest.
const MAX_INCLUDE_DEPTH: usize = 16;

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

/// A file whose text is `include!`d into a doctest, with the text it had then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DoctestInclude {
    pub file: FileId,
    pub text: Arc<str>,
}

impl DoctestInclude {
    /// Whether the file still has the text it was included with.
    pub fn is_up_to_date(&self, db: &RoverDb) -> bool {
        db.file_text(self.file)
            .is_some_and(|text| Arc::ptr_eq(&text, &self.text) || text == self.text)
    }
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
        self.inject_doctest(db, registrar, context);
    }
}

impl RsDoctestLanguageInjector {
    /// Injects the doctest of the code fence `context`, returning the files its `include!`s
    /// expanded.
    ///
    /// Like rustdoc, which compiles the doctest with the source file as its location, an
    /// `include!` line of the doctest is replaced with the text of the file it names, relative to
    /// the directory of the documented file, so that the items of a shared setup file are in scope.
    pub fn inject_doctest(
        &self,
        db: &RoverDb,
        registrar: &mut MultiHostRegistrar,
        context: &PsiNode<RsNode>,
    ) -> Vec<DoctestInclude> {
        let mut includes = Vec::new();
        let Some(context) = context.cast::<RsDocCodeFence>() else {
            return includes;
        };
        let is_valid_host =
            RsDocCodeFenceImpl::cast(context.syntax(db)).is_some_and(|fence| fence.is_valid_host());
        if !is_valid_host
            || !db
                .service::<RustProjectSettingsService>()
                .doctest_injection_enabled()
        {
            return includes;
        }

        let krate = context.containing_crate(db);
        if !krate.are_doctests_enabled() {
            return includes;
        }
        let crate_name = krate.norm_name();

        let Some(info) = DoctestInfo::from_code_fence(db, &context.syntax_node(db)) else {
            return includes;
        };
        let text = info.text.as_str();

        let ranges: Vec<TextRange> = info
            .ranges_for_injection()
            .into_iter()
            .map(|range| {
                let (start, end) = (offset(range.start()), offset(range.end()));
                let code_start = shift_forward(text, start, end, b" \t");
                let rest = &text.as_bytes()[code_start..];
                // `cargo doc` has special rules for code lines which start with `#`:
                //   * `# ` prefix is used to mark lines that should be skipped in rendered
                //     documentation.
                //   * `##` prefix is converted to `#`
                // See https://github.com/rust-lang/rust/blob/5182cc1c/src/librustdoc/html/markdown.rs#L114
                let skipped = if rest.starts_with(b"##") || rest.starts_with(b"#\n") {
                    1
                } else if rest.starts_with(b"# ") {
                    2
                } else {
                    return range;
                };
                text_range((code_start + skipped).min(end), end)
            })
            .collect();

        if ranges.is_empty() {
            return includes;
        }

        let full_injection_text: String =
            ranges.iter().map(|range| range.substring(text)).collect();

        // Rustdoc doesn't wrap doctest with `main` function and `extern crate` declaration
        // if they are present. Rustdoc uses rust parser to determine existence of them.
        // See https://github.com/rust-lang/rust/blob/f688ba608/src/librustdoc/test.rs#L427
        //
        // We use a lexer instead of parser here to reduce CPU usage. It is less strict,
        // i.e. sometimes we can think that main function exists when it's not. But such
        // code is very rare, so I think this implementation in reasonable.
        let contains_main = full_injection_text.contains("main");
        let contains_extern_crate =
            full_injection_text.contains("extern") && full_injection_text.contains("crate");
        let (already_has_main, already_has_extern_crate) = if contains_main || contains_extern_crate
        {
            let mut lexer = create_rust_psi_builder(&full_injection_text);
            let already_has_main = lexer.probe(|lexer| {
                find_token_sequence(
                    lexer,
                    &[
                        TokenPattern::Kind(SyntaxKind::FN),
                        TokenPattern::Identifier("main"),
                        TokenPattern::Kind(SyntaxKind::LPAREN),
                    ],
                )
            });
            let already_has_extern_crate = find_token_sequence(
                &mut lexer,
                &[
                    TokenPattern::Kind(SyntaxKind::EXTERN),
                    TokenPattern::Kind(SyntaxKind::CRATE),
                    TokenPattern::Identifier(&crate_name),
                ],
            );
            (already_has_main, already_has_extern_crate)
        } else {
            (false, false)
        };

        // Rustdoc makes `main` return a `Result` if the doctest ends with `(())`, so that `?`
        // can be used, e.g. with a hidden `# Ok::<(), Error>(())` line.
        // See `make_test` in `src/librustdoc/doctest.rs`.
        let returns_result = full_injection_text.trim_end().ends_with("(())");

        // Crate attributes like `#![no_std]` should always be at the start of the file
        let (attrs_end_index, crates_end_index) = partition_source(text, &ranges);

        let include_directory = context
            .syntax(db)
            .file_id()
            .and_then(|file| db.vfs().file(file)?.parent());

        let host = context.node_key();
        let injection = registrar.start_injecting(InjectedLanguage::Rust);
        for (index, range) in ranges.iter().enumerate() {
            let is_last_iteration = index == ranges.len() - 1;

            let mut prefix: Option<String> = None;
            if index == attrs_end_index && !already_has_extern_crate {
                // Yes, we want to skip the only "std" crate. Not core/alloc/etc, the "std" only
                let is_std_crate = crate_name == AutoInjectedCrates::STD
                    && krate.origin() == PackageOrigin::Stdlib;
                if !is_std_crate {
                    prefix = Some(format!("extern crate {crate_name}; "));
                }
            }
            if index == crates_end_index && !already_has_main {
                let prefix = prefix.get_or_insert_with(String::new);
                prefix.push_str("fn ");
                prefix.push_str(RsDoctestLanguageInjector::INJECTED_MAIN_NAME);
                prefix.push_str(if returns_result {
                    "() -> core::result::Result<(), impl core::fmt::Debug> {\n"
                } else {
                    "() {\n"
                });
            }

            let suffix = (is_last_iteration && !already_has_main).then_some("\n}");

            let mut range = *range;
            if let Some(included) = include_directory.and_then(|directory| {
                let path = include_path(range.substring(text))?;
                expand_include(db, directory, path, &mut Vec::new(), &mut includes)
            }) {
                prefix.get_or_insert_with(String::new).push_str(&included);
                range = TextRange::empty(range.start());
            }

            injection.add_place(prefix.as_deref(), suffix, host, range);
        }
        injection.done_injecting();
        includes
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
        if !db
            .service::<RustProjectSettingsService>()
            .doctest_injection_enabled()
        {
            return None;
        }
        let fence = PsiNode::new(code_fence.clone());
        if !fence.containing_crate(db).are_doctests_enabled() {
            return None;
        }
        // Rustdoc only sees the doc comments of the items a macro expands to; in the definition
        // they are templates, which may be completed by metavariables like `#[$doc]`
        if is_in_macro_definition(code_fence.syntax()) {
            return None;
        }
        if DoctestInfo::has_unbalanced_code_fences_before(db, code_fence) {
            return None;
        }

        let lang = fence.lang(db).map(|lang| lang.text(db)).unwrap_or_default();
        let is_rust = LANG_SPLIT_REGEX
            .split(&lang)
            .filter(|part| !part.trim().is_empty())
            .all(|part| RUST_LANG_ALIASES.contains(&part));
        if !is_rust {
            return None;
        }

        let fence_indent = fence
            .start(db)
            .text(db)
            .find(['`', '~'])
            .unwrap_or_default();
        let syntax = code_fence.syntax();
        let prev_leaf = syntax.first_token().and_then(|token| token.prev_token());
        let doc_indent = match prev_leaf {
            Some(prev_leaf) if prev_leaf.kind() == SyntaxKind::WHITE_SPACE.raw() => prev_leaf
                .prev_token()
                .filter(|it| it.kind() == SyntaxKind::DOC_GAP.raw())
                .map_or(0, |_| prev_leaf.text().len()),
            _ => 0,
        };

        let fence_start = offset(syntax.text_range().start());
        let mut is_after_new_line = false;
        let mut contents = Vec::new();

        for element in syntax.children_with_tokens() {
            let element_start = offset(element.text_range().start()) - fence_start;
            if element.kind() == SyntaxKind::DOC_DATA.raw() {
                is_after_new_line = false;
                let element_end = offset(element.text_range().end()) - fence_start;
                contents.push(Content::DocData {
                    range: text_range(element_start, element_end),
                });
            } else if element.kind() == SyntaxKind::WHITE_SPACE.raw() {
                let mut prev_index = None;
                for index in indices_of_newline(&element.text()) {
                    if is_after_new_line {
                        let start = prev_index.map_or(0, |prev_index| prev_index + 1);
                        contents.push(Content::EmptyLine {
                            range: text_range(element_start + start, element_start + index + 1),
                        });
                    }
                    is_after_new_line = true;
                    prev_index = Some(index);
                }
            }
        }

        Some(DoctestInfo {
            doc_indent,
            fence_indent,
            contents,
            text: fence.text(db),
        })
    }

    pub fn has_unbalanced_code_fences_before(db: &RoverDb, context: &RsDocCodeFence) -> bool {
        let Some(containing_doc) = context
            .syntax()
            .ancestors()
            .skip(1)
            .find_map(RsDocComment::cast)
            .map(PsiNode::new)
        else {
            return false;
        };
        let Some(doc_owner) = containing_doc.ancestor_strict::<AnyRsDocAndAttributeOwner>(db)
        else {
            return false;
        };
        for doc_element in doc_owner.doc_elements(db, true) {
            // Ignore `#[doc = ""]` attributes for now
            let Some(doc_comment) = doc_element.cast::<RsDocComment>() else {
                continue;
            };
            if doc_comment == containing_doc {
                return false;
            }

            if doc_comment
                .code_fences(db)
                .iter()
                .any(|fence| fence.end(db).is_none())
            {
                Testmarks::UNBALANCED_CODE_FENCE.hit();
                return true;
            }
        }

        false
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
        is_in_injected_file(db, self)
    }

    fn is_inside_injection(&self, db: &RoverDb) -> bool {
        is_in_injected_file(db, self)
    }
}

pub trait RsDoctestLanguageInjectorRsFunctionExt {
    /// Checks if this is the synthetic main function generated for doctests.
    fn is_doctest_injected_main(&self, db: &RoverDb) -> bool;
}

impl RsDoctestLanguageInjectorRsFunctionExt for PsiNode<RsFunction> {
    fn is_doctest_injected_main(&self, db: &RoverDb) -> bool {
        self.name(db).as_deref() == Some(RsDoctestLanguageInjector::INJECTED_MAIN_NAME)
            && self.is_doctest_injection(db)
            && self
                .parent(db)
                .is_some_and(|parent| parent.kind() == SyntaxKind::FILE)
    }
}

/// Whether the file of `element`, looking through code fragments into the files of their
/// contexts, is a Rust file injected into a host element. The only Rust injections are doctests.
fn is_in_injected_file(db: &RoverDb, element: &impl PsiElement) -> bool {
    let mut file = element.containing_file(db);
    while let Some(current) = file {
        match current {
            RsFileBase::File(file) => {
                return file
                    .psi_node()
                    .as_ast()
                    .is_some_and(|root| is_doctest_injection_tree(root.syntax()));
            }
            RsFileBase::CodeFragment(fragment) => {
                file = fragment.context().containing_file(db);
            }
        }
    }
    false
}

fn is_in_macro_definition(node: &SyntaxNode) -> bool {
    node.ancestors().any(|ancestor| {
        matches!(
            SyntaxKind::from_raw(ancestor.kind()),
            Some(
                SyntaxKind::MACRO_BODY
                    | SyntaxKind::MACRO_CASE
                    | SyntaxKind::MACRO_PATTERN_CONTENTS
                    | SyntaxKind::MACRO_EXPANSION_CONTENTS
            )
        )
    })
}

/// The path of the `include!` that `line` consists of.
fn include_path(line: &str) -> Option<&str> {
    let captures = INCLUDE_LINE_REGEX.captures(line)?;
    Some(captures.get(1)?.as_str())
}

/// The text of the file at `path` relative to `directory`, with its own `include!` lines
/// expanded relative to its directory. `stack` holds the files being expanded, `includes`
/// collects every expanded file.
fn expand_include(
    db: &RoverDb,
    directory: VirtualFile<'_>,
    path: &str,
    stack: &mut Vec<FileId>,
    includes: &mut Vec<DoctestInclude>,
) -> Option<String> {
    let file = directory.find_file_by_maybe_relative_path(path)?;
    let file_id = file.file_id();
    if stack.len() >= MAX_INCLUDE_DEPTH || stack.contains(&file_id) {
        return None;
    }
    let text = db.file_text(file_id)?;
    if !includes.iter().any(|include| include.file == file_id) {
        includes.push(DoctestInclude {
            file: file_id,
            text: text.clone(),
        });
    }
    let file_directory = file.parent()?;
    stack.push(file_id);
    let mut result = String::with_capacity(text.len() + 1);
    for line in text.split_inclusive('\n') {
        match include_path(line)
            .and_then(|path| expand_include(db, file_directory, path, stack, includes))
        {
            Some(included) => result.push_str(&included),
            None => result.push_str(line),
        }
    }
    stack.pop();
    if !result.ends_with('\n') {
        result.push('\n');
    }
    Some(result)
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

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(text: &str) -> Vec<TextRange> {
        let mut start = 0;
        text.split_inclusive('\n')
            .map(|line| {
                let range = text_range(start, start + line.len());
                start += line.len();
                range
            })
            .collect()
    }

    #[test]
    fn partition_attrs_and_crates() {
        let text = "#![no_std]\n// c\nextern crate foo;\n\nlet a = 1;\n";
        assert_eq!(partition_source(text, &lines(text)), (2, 4));
    }

    #[test]
    fn partition_code_only() {
        let text = "let a = 1;\nlet b = 2;\n";
        assert_eq!(partition_source(text, &lines(text)), (0, 0));
    }

    #[test]
    fn ranges_skip_fence_indent() {
        let text = "  ```\n  let a = 1;\n  ```";
        let info = DoctestInfo {
            doc_indent: 0,
            fence_indent: 2,
            contents: vec![Content::DocData {
                range: text_range(8, 18),
            }],
            text: text.to_owned(),
        };
        let ranges = info.ranges_for_injection();
        assert_eq!(ranges, vec![text_range(8, 19)]);
        assert_eq!(ranges[0].substring(text), "let a = 1;\n");
    }

    #[test]
    fn token_sequence() {
        let mut builder = create_rust_psi_builder("fn foo() {} fn main() {}");
        let seq = [
            TokenPattern::Kind(SyntaxKind::FN),
            TokenPattern::Identifier("main"),
            TokenPattern::Kind(SyntaxKind::LPAREN),
        ];
        assert!(find_token_sequence(&mut builder, &seq));
        let mut builder = create_rust_psi_builder("fn foo() {}");
        assert!(!find_token_sequence(&mut builder, &seq));
    }
}
