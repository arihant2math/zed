//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/decl/DeclMacroExpander.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_base::openapiext::testmark::Testmark;
use rover_db::RoverDb;
use rover_syntax::builder::PsiBuilder;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::generated::{RsMacroBindingGroup, RsMacroCase, RsMacroPatternContents};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_COMMENTS, RS_LITERALS, token_set_of};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use super::fragment_kind::FragmentKind;
use crate::macros::errors::{DeclMacroExpansionError, MacroMatchingError};
use crate::macros::macro_expander::MacroExpander;
use crate::macros::range_map::{MappedTextRange, RangeMap};
use crate::macros::rs_macro_call_data::RsMacroCallData;
use crate::macros::rs_macro_data::RsDeclMacroData;

/// The actual algorithm for expansion is not too hard, but is pretty tricky.
/// `MacroSubstitution` structure is the key to understanding what we are doing here.
///
/// On the high level, it stores mapping from meta variables to the bits of
/// syntax it should be substituted with. For example, if `$e:expr` is matched
/// with `1 + 1` by macro_rules, the `MacroSubstitution` will store `$e -> 1 + 1`.
///
/// The tricky bit is dealing with repetitions (`$()*`). Consider this example:
///
/// ```text
/// macro_rules! foo {
///     ($($ i:ident $($ e:expr),*);*) => {
///         $(fn $ i() { $($ e);*; })*
///     }
/// }
/// foo! { foo 1,2,3; bar 4,5,6 }
/// ```
///
/// Here, the `$i` meta variable is matched first with `foo` and then with
/// `bar`, and `$e` is matched in turn with `1`, `2`, `3`, `4`, `5`, `6`.
///
/// To represent such "multi-mappings", we use a recursive structures: we map
/// variables not to values, but to *lists* of values or other lists (that is,
/// to the trees).
///
/// For the above example, the MacroSubstitution would store
///
/// ```text
/// i -> [foo, bar]
/// e -> [[1, 2, 3], [4, 5, 6]]
/// ```
///
/// The comment is copied from
/// [rust-analyzer](https://github.com/rust-analyzer/rust-analyzer/blob/2dd8ba2b21/crates/ra_mbe/src/mbe_expander.rs#L58).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MacroSubstitution {
    pub variables: FxHashMap<SmolStr, MetaVarValue>,
}

impl MacroSubstitution {
    fn get_var(&self, name: &str, nesting: &mut [NestingState]) -> VarLookupResult {
        todo!()
    }
}

enum VarLookupResult {
    Ok(MetaVarValueFragment),
    None,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MetaVarValue {
    Fragment(MetaVarValueFragment),
    Group(Vec<MetaVarValue>),
    EmptyGroup,
}

/// A piece of a macro call body matched by a meta variable. `offset_in_call_body` is `None` for
/// synthetic fragments like `$crate`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MetaVarValueFragment {
    pub value: String,
    pub kind: Option<FragmentKind>,
    pub element_type: Option<SyntaxKind>,
    pub offset_in_call_body: Option<u32>,
}

#[derive(Debug, Clone, Copy, Default)]
struct NestingState {
    idx: usize,
    hit: bool,
    at_the_end: bool,
}

/// Expansions longer than this are rejected.
const LARGE_FOR_CONTENT_LOADING: usize = 20 * 1024 * 1024;

const USELESS_PARENS_EXPRS: TokenSet = token_set_of(&[
    LIT_EXPR, MACRO_EXPR, PATH_EXPR, PAREN_EXPR, TUPLE_EXPR, ARRAY_EXPR, UNIT_EXPR, BLOCK_EXPR,
]);

/// The expander of `macro_rules!` macros.
#[derive(Debug, Clone, Copy, Default)]
pub struct DeclMacroExpander;

impl DeclMacroExpander {
    pub const EXPANDER_VERSION: i32 = 20;

    pub fn new() -> DeclMacroExpander {
        DeclMacroExpander
    }

    fn find_matching_pattern(
        &self,
        db: &RoverDb,
        def: &RsDeclMacroData,
        call: &RsMacroCallData,
    ) -> Result<MatchedPattern, DeclMacroExpansionError> {
        todo!()
    }

    fn substitute_macro(
        &self,
        root: &SyntaxNode,
        subst: &MacroSubstitution,
    ) -> Result<(String, RangeMap), DeclMacroExpansionError> {
        todo!()
    }

    fn substitute_macro_into(
        &self,
        sb: &mut MacroStringBuilder,
        ranges: &mut Vec<MappedTextRange>,
        root: &SyntaxNode,
        subst: &MacroSubstitution,
        nesting: &mut Vec<NestingState>,
    ) -> bool {
        todo!()
    }

    fn check_ranges(&self, call: &RsMacroCallData, expanded_text: &str, ranges: &RangeMap) {
        todo!()
    }
}

impl MacroExpander<RsDeclMacroData, DeclMacroExpansionError> for DeclMacroExpander {
    fn expand_macro_as_text_with_err(
        &self,
        db: &RoverDb,
        def: &RsDeclMacroData,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), DeclMacroExpansionError> {
        todo!()
    }
}

#[derive(Debug, Clone)]
struct MatchedPattern {
    case: RsMacroCase,
    subst: MacroSubstitution,
    ranges: RangeMap,
}

#[derive(Debug, Default)]
struct MacroStringBuilder {
    inner: String,
    last_fragment: Option<MetaVarValueFragment>,
}

impl MacroStringBuilder {
    fn len(&self) -> usize {
        self.inner.len()
    }

    fn append(&mut self, s: &str) {
        todo!()
    }

    /// Ensures that the buffer ends (or `s` starts) with a whitespace and appends `s` to the
    /// buffer.
    fn safe_append_str(&mut self, s: &str) {
        todo!()
    }

    fn safe_append_fragment(&mut self, fragment: &MetaVarValueFragment) {
        todo!()
    }

    fn delete(&mut self, start: usize, end: usize) {
        todo!()
    }
}

/// A synthetic identifier produced from `$crate` metavar expansion.
///
/// We can't just expand `$crate` to something like `::crate_name` because
/// we can pass a result of `$crate` expansion to another macro as a single identifier.
///
/// Let's look at the example:
/// ```text
/// // foo_crate
/// macro_rules! foo {
///     () => { bar!($crate); } // $crate consumed as a single identifier by `bar!`
/// }
/// // bar_crate
/// macro_rules! bar {
///     ($i:ident) => { fn f() { $i::some_item(); } }
/// }
/// // baz_crate
/// mod baz {
///     foo!();
/// }
/// ```
/// Imagine that macros `foo`, `bar` and the foo's call are located in different
/// crates. In this case, when expanding `foo!()`, we should expand $crate to
/// `::foo_crate`. This `::` is needed to make the path to the crate guaranteed
/// absolutely (and also to make it work on rust 2015 edition).
/// Ok, let's look at the result of single step of `foo` macro expansion:
/// `foo!()` => `bar!(::foo_crate)`. Syntactic construction `::foo_crate` consists
/// of 2 tokens: `::` and `foo_crate` (identifier). BUT `bar` expects a single
/// identifier as an input! And this is successfully complied by the rust compiler!!
///
/// The secret is that we should not really expand `$crate` to `::foo_crate`.
/// We should expand it to "something" that can be passed to another macro
/// as a single identifier.
///
/// Rustc figures it out by synthetic token (without text representation).
/// Rustc can do it this way because its macro substitution is based on AST.
/// But our expansion is text-based, so we must provide something textual
/// that can be parsed as an identifier.
///
/// It's a very awful hack and we know it.
/// DON'T TRY THIS AT HOME
pub const MACRO_DOLLAR_CRATE_IDENTIFIER: &str = "IntellijRustDollarCrate";

pub static MACRO_DOLLAR_CRATE_IDENTIFIER_REGEX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(MACRO_DOLLAR_CRATE_IDENTIFIER).expect("invariant: valid regex"));

pub type MacroMatchingResult = Result<MacroSubstitution, MacroMatchingError>;
pub type GroupMatchingResult = Result<Vec<MacroSubstitution>, MacroMatchingError>;

/// The flattened pattern of a macro case: its tokens, bindings and binding groups without
/// whitespace and comments.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MacroPattern {
    pattern: Vec<SyntaxElement>,
}

impl MacroPattern {
    pub fn pattern(&self) -> &[SyntaxElement] {
        &self.pattern
    }

    pub fn match_(&self, macro_call_body: &mut PsiBuilder) -> MacroMatchingResult {
        todo!()
    }

    fn is_empty(&self) -> bool {
        self.pattern.is_empty()
    }

    fn match_partial(&self, macro_call_body: &mut PsiBuilder) -> MacroMatchingResult {
        todo!()
    }

    fn match_group(
        &self,
        group: &RsMacroBindingGroup,
        macro_call_body: &mut PsiBuilder,
    ) -> GroupMatchingResult {
        todo!()
    }

    pub fn value_of(psi: Option<&RsMacroPatternContents>) -> MacroPattern {
        todo!()
    }
}

fn err<T, E>(ctor: impl FnOnce(u32) -> E, macro_call_body: &mut PsiBuilder) -> Result<T, E> {
    Err(ctor(macro_call_body.current_offset().into()))
}

fn flatten(nodes: impl Iterator<Item = SyntaxElement>) -> Vec<SyntaxElement> {
    todo!()
}

fn children_skip_whitespace_and_comments(node: &SyntaxNode) -> impl Iterator<Item = SyntaxElement> {
    node.children_with_tokens()
        .filter(|it| it.kind() != WHITE_SPACE.raw() && !RS_COMMENTS.contains(it.kind()))
}

fn macro_case_pattern(case: &RsMacroCase) -> MacroPattern {
    todo!()
}

const COMPARE_BY_TEXT_TOKES: TokenSet =
    token_set_of(&[IDENTIFIER, QUOTE_IDENTIFIER]).union(RS_LITERALS);

pub trait DeclMacroExpanderExt {
    /// Consumes the (possibly collapsed) current token if it is the same token as `node`.
    fn is_same_token(&mut self, node: &SyntaxElement) -> bool;
}

impl DeclMacroExpanderExt for PsiBuilder {
    fn is_same_token(&mut self, node: &SyntaxElement) -> bool {
        todo!()
    }
}

/// Testmarks of `macro_rules!` matching and substitution.
#[derive(Debug, Clone, Copy)]
pub struct MacroExpansionMarks;

impl MacroExpansionMarks {
    pub const FAIL_MATCH_PATTERN_BY_TOKEN: Testmark =
        Testmark::new("MacroExpansionMarks.FailMatchPatternByToken");
    pub const FAIL_MATCH_PATTERN_BY_EXTRA_INPUT: Testmark =
        Testmark::new("MacroExpansionMarks.FailMatchPatternByExtraInput");
    pub const FAIL_MATCH_PATTERN_BY_BINDING_TYPE: Testmark =
        Testmark::new("MacroExpansionMarks.FailMatchPatternByBindingType");
    pub const FAIL_MATCH_GROUP_BY_SEPARATOR: Testmark =
        Testmark::new("MacroExpansionMarks.FailMatchGroupBySeparator");
    pub const FAIL_MATCH_GROUP_TOO_FEW_ELEMENTS: Testmark =
        Testmark::new("MacroExpansionMarks.FailMatchGroupTooFewElements");
    pub const QUESTION_MARK_GROUP_END: Testmark =
        Testmark::new("MacroExpansionMarks.QuestionMarkGroupEnd");
    pub const GROUP_INPUT_END1: Testmark = Testmark::new("MacroExpansionMarks.GroupInputEnd1");
    pub const GROUP_INPUT_END2: Testmark = Testmark::new("MacroExpansionMarks.GroupInputEnd2");
    pub const GROUP_INPUT_END3: Testmark = Testmark::new("MacroExpansionMarks.GroupInputEnd3");
    pub const GROUP_MATCHED_EMPTY_TT: Testmark =
        Testmark::new("MacroExpansionMarks.GroupMatchedEmptyTT");
    pub const SUBST_META_VAR_NOT_FOUND: Testmark =
        Testmark::new("MacroExpansionMarks.SubstMetaVarNotFound");
    pub const DOCS_LOWERING: Testmark = Testmark::new("MacroExpansionMarks.DocsLowering");
}
