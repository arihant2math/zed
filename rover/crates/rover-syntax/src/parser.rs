//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/parser/RustParserDefinition.kt
//!
//! The pure syntax part of the Rust parser definition: the configuration of Rust
//! [`PsiBuilder`]s and the entry points parsing files, macro bodies and arguments, code
//! fragments and macro expansions into lossless syntax trees.

mod codec;
pub mod generated_parser;
pub mod rust_parser_util;
pub mod util;

#[cfg(test)]
mod tests;

use std::borrow::Cow;
use std::fmt;
use std::marker::PhantomData;
use std::sync::OnceLock;

use rover_base::ids::FileId;
use rover_base::text::{TextRange, TextSize};

use crate::ast_traits::{AstChildren, AstNode, support};
use crate::builder::{Modifiers, PsiBuilder, PsiBuilderConfig, true_condition};
use crate::doc_syntax::is_doc_comment_leaf_token;
use crate::generated::SyntaxKind::{self, *};
use crate::generated::{
    RsExpressionCodeFragmentElement, RsInnerAttr, RsMacroArgument, RsMacroBody,
    RsReplCodeFragmentElement, RsStatementCodeFragmentElement, RsTypePathCodeFragmentElement,
    RsTypeReferenceCodeFragmentElement, RsValuePathCodeFragmentElement,
};
use crate::green::{GreenElement, GreenLazyNode, GreenNode, RawSyntaxKind};
use crate::lexer::{Lexer, RsLexer};
use crate::red::{SyntaxElement, SyntaxNode, SyntaxToken, TreeOrigin};
use crate::token_set::TokenSet;
use crate::token_type::{RS_ALL_STRING_LITERALS, RS_COMMENTS, RS_DOC_COMMENTS, token_set_of};

pub use self::codec::{TREE_ENCODING_VERSION, decode_file_tree, encode_file_tree};
pub use self::util::{create_adapted_rust_psi_builder, create_rust_psi_builder};

/// Should be increased after any change of lexer rules.
pub const LEXER_VERSION: u32 = 6;

/// Should be increased after any change of parser rules.
pub const PARSER_VERSION: u32 = LEXER_VERSION + 51;

/// The tokens Rust string literals consist of.
pub const STRING_LITERAL_ELEMENTS: TokenSet = RS_ALL_STRING_LITERALS;

/// The language specific configuration of Rust [`PsiBuilder`]s.
pub static RUST_PSI_BUILDER_CONFIG: PsiBuilderConfig = PsiBuilderConfig {
    whitespaces: token_set_of(&[WHITE_SPACE]),
    comments: RS_COMMENTS,
    error_kind: ERROR.raw(),
    dummy_block_kind: DUMMY_BLOCK.raw(),
    braces: Some((LBRACE.raw(), RBRACE.raw())),
    left_bound_kinds: token_set_of(&[ERROR]),
    lazy_kinds: token_set_of(&[BLOCK, MACRO_BODY, MACRO_ARGUMENT]),
    lazy_parser: Some(parse_lazy_node),
    extends_sets: generated_parser::EXTENDS_SETS,
    case_sensitive: true,
    token_name,
};

fn token_name(kind: RawSyntaxKind) -> &'static str {
    SyntaxKind::from_raw(kind).map_or("<unknown>", SyntaxKind::debug_name)
}

/// Parses the contents of the lazily parsed nodes: function bodies, macro bodies and macro
/// arguments. The text is lexed anew, as the tokens of the enclosing builder may have been
/// remapped by backtracked rules.
fn parse_lazy_node(lazy: &GreenLazyNode) -> Option<GreenNode> {
    let kind = SyntaxKind::from_raw(lazy.kind())?;
    let mut builder = create_rust_psi_builder(lazy.text());
    match kind {
        BLOCK => parse_block(&mut builder),
        MACRO_BODY | MACRO_ARGUMENT => generated_parser::parse(&mut builder, kind),
        _ => return None,
    }
    Some(builder.build_tree())
}

/// Parses a code block into a tree rooted at a `BLOCK` node. There is no grammar rule for
/// `BLOCK` itself, so `InnerAttrsAndBlock` (whose element type is `BLOCK`) is collapsed into
/// the root.
fn parse_block(builder: &mut PsiBuilder) {
    let marker = builder.enter_section(0, Modifiers::COLLAPSE, None, None);
    let result = generated_parser::inner_attrs_and_block(builder, 0);
    builder.exit_section(
        0,
        Some(marker),
        Some(BLOCK.raw()),
        result,
        true,
        Some(&true_condition),
    );
}

/// A syntax error: the message of an error node and its range.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SyntaxError {
    pub message: String,
    pub range: TextRange,
}

impl fmt::Display for SyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} at {:?}", self.message, self.range)
    }
}

/// The result of parsing: a syntax tree whose root is a `T`, and the syntax errors in it.
///
/// The syntax errors are collected on first access, as doing so parses all lazily parsed
/// nodes of the tree.
pub struct Parse<T> {
    root: SyntaxNode,
    syntax_errors: OnceLock<Vec<SyntaxError>>,
    _node: PhantomData<fn() -> T>,
}

impl<T> Clone for Parse<T> {
    fn clone(&self) -> Parse<T> {
        Parse {
            root: self.root.clone(),
            syntax_errors: self.syntax_errors.clone(),
            _node: PhantomData,
        }
    }
}

impl<T> fmt::Debug for Parse<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Parse")
            .field("root", &self.root)
            .finish_non_exhaustive()
    }
}

impl<T: AstNode> Parse<T> {
    fn new(green: GreenNode, origin: TreeOrigin) -> Parse<T> {
        Parse {
            root: SyntaxNode::new_root(green, origin),
            syntax_errors: OnceLock::new(),
            _node: PhantomData,
        }
    }

    pub fn tree(&self) -> T {
        T::cast(self.root.clone()).expect("invariant: the root has the kind it was parsed as")
    }

    pub fn syntax_node(&self) -> SyntaxNode {
        self.root.clone()
    }

    pub fn green(&self) -> &GreenNode {
        self.root.green()
    }

    pub fn origin(&self) -> &TreeOrigin {
        self.root.origin()
    }

    /// The errors of all error nodes of the tree, in tree order.
    pub fn syntax_errors(&self) -> &[SyntaxError] {
        self.syntax_errors
            .get_or_init(|| collect_syntax_errors(&self.root))
    }

    pub fn has_errors(&self) -> bool {
        !self.syntax_errors().is_empty()
    }

    /// The tree if it has no syntax errors.
    pub fn ok(self) -> Result<T, Vec<SyntaxError>> {
        let errors = self.syntax_errors().to_vec();
        if errors.is_empty() {
            Ok(self.tree())
        } else {
            Err(errors)
        }
    }
}

fn collect_syntax_errors(root: &SyntaxNode) -> Vec<SyntaxError> {
    root.descendants()
        .filter(|node| node.kind() == ERROR.raw())
        .map(|node| SyntaxError {
            message: node.error_message().unwrap_or_default().to_owned(),
            range: node.text_range(),
        })
        .collect()
}

/// The root of the syntax tree of a Rust file.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RsFile(SyntaxNode);

impl AstNode for RsFile {
    fn can_cast(kind: RawSyntaxKind) -> bool {
        kind == FILE.raw()
    }

    fn cast(syntax: SyntaxNode) -> Option<RsFile> {
        Self::can_cast(syntax.kind()).then(|| RsFile(syntax))
    }

    fn syntax(&self) -> &SyntaxNode {
        &self.0
    }
}

impl RsFile {
    pub fn shebang_line(&self) -> Option<SyntaxToken> {
        support::token(&self.0, SHEBANG_LINE.raw())
    }

    pub fn inner_attr_list(&self) -> AstChildren<RsInnerAttr> {
        support::children(&self.0)
    }
}

fn parse_text(text: &str, root: SyntaxKind) -> GreenNode {
    let mut builder = create_rust_psi_builder(text);
    generated_parser::parse(&mut builder, root);
    builder.build_tree()
}

/// Parses the contents of the physical file `file_id`.
pub fn parse_file(text: &str, file_id: FileId) -> Parse<RsFile> {
    parse_file_with_origin(text, TreeOrigin::Physical(file_id))
}

/// Parses `text` as a Rust file with the given origin.
pub fn parse_file_with_origin(text: &str, origin: TreeOrigin) -> Parse<RsFile> {
    Parse::new(parse_text(text, FILE), origin)
}

/// Parses a `macro_rules!` body, braces included, into a detached tree.
pub fn parse_macro_body(text: &str) -> Parse<RsMacroBody> {
    Parse::new(parse_text(text, MACRO_BODY), TreeOrigin::synthetic())
}

/// Parses a macro call argument, braces included, into a detached tree.
pub fn parse_macro_argument(text: &str) -> Parse<RsMacroArgument> {
    Parse::new(parse_text(text, MACRO_ARGUMENT), TreeOrigin::synthetic())
}

pub fn parse_expression_code_fragment(
    text: &str,
    origin: TreeOrigin,
) -> Parse<RsExpressionCodeFragmentElement> {
    Parse::new(parse_text(text, EXPRESSION_CODE_FRAGMENT_ELEMENT), origin)
}

pub fn parse_statement_code_fragment(
    text: &str,
    origin: TreeOrigin,
) -> Parse<RsStatementCodeFragmentElement> {
    Parse::new(parse_text(text, STATEMENT_CODE_FRAGMENT_ELEMENT), origin)
}

pub fn parse_type_reference_code_fragment(
    text: &str,
    origin: TreeOrigin,
) -> Parse<RsTypeReferenceCodeFragmentElement> {
    Parse::new(
        parse_text(text, TYPE_REFERENCE_CODE_FRAGMENT_ELEMENT),
        origin,
    )
}

pub fn parse_value_path_code_fragment(
    text: &str,
    origin: TreeOrigin,
) -> Parse<RsValuePathCodeFragmentElement> {
    Parse::new(parse_text(text, VALUE_PATH_CODE_FRAGMENT_ELEMENT), origin)
}

pub fn parse_type_path_code_fragment(
    text: &str,
    origin: TreeOrigin,
) -> Parse<RsTypePathCodeFragmentElement> {
    Parse::new(parse_text(text, TYPE_PATH_CODE_FRAGMENT_ELEMENT), origin)
}

pub fn parse_repl_code_fragment(
    text: &str,
    origin: TreeOrigin,
) -> Parse<RsReplCodeFragmentElement> {
    Parse::new(parse_text(text, REPL_CODE_FRAGMENT_ELEMENT), origin)
}

/// The syntactic context a macro call is expanded in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MacroExpansionContext {
    Expr,
    Pat,
    Type,
    Stmt,
    MetaItemValue,
    Item,
}

impl MacroExpansionContext {
    /// Wraps the expanded text into an item so that it can be parsed as a file. Keep in sync
    /// with [`MacroExpansionContext::expansion_file_start_offset`].
    pub fn prepare_expanded_text_for_parsing(self, expanded_text: &str) -> Cow<'_, str> {
        match self {
            MacroExpansionContext::Expr => format!("const C:T={expanded_text};").into(),
            MacroExpansionContext::Pat => format!("fn f({expanded_text}:())").into(),
            MacroExpansionContext::Type => format!("type T={expanded_text};").into(),
            MacroExpansionContext::Stmt => format!("fn f(){{{expanded_text}}}").into(),
            MacroExpansionContext::MetaItemValue => {
                format!("#[a={expanded_text}]fn f(){{}}").into()
            }
            MacroExpansionContext::Item => expanded_text.into(),
        }
    }

    /// The offset of the expanded text in the text prepared for parsing.
    pub fn expansion_file_start_offset(self) -> TextSize {
        TextSize::new(match self {
            MacroExpansionContext::Expr => 10,
            MacroExpansionContext::Pat => 5,
            MacroExpansionContext::Type => 7,
            MacroExpansionContext::Stmt => 7,
            MacroExpansionContext::MetaItemValue => 4,
            MacroExpansionContext::Item => 0,
        })
    }
}

/// Parses the text a macro call expanded to in the context `kind`. The resulting file
/// contains the expansion wrapped as described in
/// [`MacroExpansionContext::prepare_expanded_text_for_parsing`].
pub fn parse_macro_expansion(
    text: &str,
    kind: MacroExpansionContext,
    origin: TreeOrigin,
) -> Parse<RsFile> {
    let prepared = kind.prepare_expanded_text_for_parsing(text);
    parse_file_with_origin(&prepared, origin)
}

/// Parses the Rust path of a doc comment link destination, returning the nodes of the path or
/// `None` if the text is not a valid path.
pub fn parse_doc_link_path(text: &str) -> Option<Vec<GreenElement>> {
    let mut builder = create_rust_psi_builder(text);
    let marker = builder.enter_section(0, Modifiers::empty(), None, None);
    if !generated_parser::type_path_generic_args(&mut builder, 0) {
        return None;
    }
    builder.exit_section(
        0,
        Some(marker),
        Some(DOC_LINK_DEFINITION.raw()),
        true,
        true,
        Some(&true_condition),
    );
    let tree = builder.build_tree();
    if tree
        .children()
        .iter()
        .any(|child| child.element.kind() == ERROR.raw())
    {
        return None;
    }
    Some(
        tree.children()
            .iter()
            .map(|child| child.element.clone())
            .collect(),
    )
}

/// Whether two adjacent elements need whitespace between them, IntelliJ's
/// `ParserDefinition.SpaceRequirements`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpaceRequirements {
    May,
    Must,
    MustNot,
    MustLineBreak,
}

pub fn space_existence_type_between_tokens(
    left: &SyntaxElement,
    right: &SyntaxElement,
) -> SpaceRequirements {
    let left_kind = SyntaxKind::from_raw(left.kind());
    let right_kind = SyntaxKind::from_raw(right.kind());
    if left_kind == Some(EOL_COMMENT) {
        return SpaceRequirements::MustLineBreak;
    }
    // A doc comment matches both as a whole element and by its first and last leaves, which
    // are doc leaf tokens once the comment is expanded.
    let is_doc_leaf = |kind: Option<SyntaxKind>| {
        kind.is_some_and(|kind| {
            is_doc_comment_leaf_token(kind) || RS_DOC_COMMENTS.contains(kind.raw())
        })
    };
    let parent_is_path = |element: &SyntaxElement| {
        element
            .parent()
            .is_some_and(|parent| parent.kind() == PATH.raw())
    };
    if is_doc_leaf(left_kind) {
        return if is_doc_leaf(right_kind) || parent_is_path(right) {
            SpaceRequirements::May
        } else {
            SpaceRequirements::MustLineBreak
        };
    }
    if is_doc_leaf(right_kind) && parent_is_path(left) {
        return SpaceRequirements::May;
    }
    can_stick_tokens_together_by_lexer(left, right)
}

/// Whether the concatenated texts of `left` and `right` lex back into the same two tokens,
/// IntelliJ's `LanguageUtil.canStickTokensTogetherByLexer`.
pub(crate) fn can_stick_tokens_together_by_lexer(
    left: &SyntaxElement,
    right: &SyntaxElement,
) -> SpaceRequirements {
    let left_text = left.text();
    let text = format!("{left_text}{}", right.text());
    let mut lexer = RsLexer::new(&text);
    if lexer.token_type().map(SyntaxKind::raw) != Some(left.kind())
        || lexer.token_end() != left_text.len()
    {
        return SpaceRequirements::Must;
    }
    lexer.advance();
    if lexer.token_end() != text.len()
        || lexer.token_type().map(SyntaxKind::raw) != Some(right.kind())
    {
        return SpaceRequirements::Must;
    }
    SpaceRequirements::May
}
