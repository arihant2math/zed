//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/decl/DeclMacroExpander.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_base::cancel::check_canceled_current;
use rover_base::openapiext::testmark::Testmark;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::builder::PsiBuilder;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::generated::{
    RsMacroBinding, RsMacroBindingGroup, RsMacroCase, RsMacroExpansionReferenceGroup,
    RsMacroPatternContents, RsMacroReference,
};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::parser::create_adapted_rust_psi_builder;
use rover_syntax::parser::rust_parser_util::collapsed_token_type;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_COMMENTS, RS_LITERALS, RS_REGULAR_COMMENTS, token_set_of};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use super::fragment_kind::FragmentKind;
use crate::macros::docs_lowering::DocsLoweringExt;
use crate::macros::errors::{DeclMacroExpansionError, MacroMatchingError};
use crate::macros::macro_call_body::MacroCallBody;
use crate::macros::macro_expander::MacroExpander;
use crate::macros::range_map::{MappedTextRange, RangeMap, merge_add};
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
        let Some(mut value) = self.variables.get(name) else {
            return VarLookupResult::None;
        };
        for state in nesting.iter_mut() {
            state.hit = true;
            value = match value {
                MetaVarValue::Fragment(_) => break,
                MetaVarValue::Group(nested) => match nested.get(state.idx) {
                    Some(nested) => nested,
                    None => {
                        state.at_the_end = true;
                        return VarLookupResult::Error;
                    }
                },
                MetaVarValue::EmptyGroup => {
                    state.at_the_end = true;
                    return VarLookupResult::Error;
                }
            };
        }
        match value {
            MetaVarValue::Fragment(fragment) => VarLookupResult::Ok(fragment.clone()),
            MetaVarValue::Group(_) | MetaVarValue::EmptyGroup => VarLookupResult::Error,
        }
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
        _db: &RoverDb,
        def: &RsDeclMacroData,
        call: &RsMacroCallData,
    ) -> Result<MatchedPattern, DeclMacroExpansionError> {
        let MacroCallBody::FunctionLike { text } = &call.macro_body else {
            return Err(DeclMacroExpansionError::DefSyntax);
        };
        let (mut macro_call_body, ranges) =
            create_adapted_rust_psi_builder(text).lower_doc_comments_to_adapted_psi_builder();
        macro_call_body.eof(); // skip whitespace
        let mut start = macro_call_body.mark();
        let Some(macro_body) = def.macro_body() else {
            return Err(DeclMacroExpansionError::DefSyntax);
        };

        let mut errors = Vec::new();
        for case in macro_body.macro_case_list() {
            match macro_case_pattern(&case).match_(&mut macro_call_body) {
                Ok(subst) => {
                    return Ok(MatchedPattern {
                        case,
                        subst,
                        ranges,
                    });
                }
                Err(error) => {
                    errors.push(error);
                    start.rollback_to(&mut macro_call_body);
                    start = macro_call_body.mark();
                }
            }
        }

        Err(DeclMacroExpansionError::Matching(errors))
    }

    fn substitute_macro(
        &self,
        root: &SyntaxNode,
        subst: &MacroSubstitution,
    ) -> Result<(String, RangeMap), DeclMacroExpansionError> {
        let mut sb = MacroStringBuilder::default();
        let mut ranges = Vec::new();
        if !self.substitute_macro_into(&mut sb, &mut ranges, root, subst, &mut Vec::new()) {
            if sb.len() > LARGE_FOR_CONTENT_LOADING {
                return Err(DeclMacroExpansionError::TooLargeExpansion);
            }
            return Err(DeclMacroExpansionError::DefSyntax);
        }
        Ok((sb.inner, RangeMap::new(ranges)))
    }

    fn substitute_macro_into(
        &self,
        sb: &mut MacroStringBuilder,
        ranges: &mut Vec<MappedTextRange>,
        root: &SyntaxNode,
        subst: &MacroSubstitution,
        nesting: &mut Vec<NestingState>,
    ) -> bool {
        if sb.len() > LARGE_FOR_CONTENT_LOADING {
            return false;
        }

        for child in root.children_with_tokens() {
            let kind = child.kind();
            if RS_REGULAR_COMMENTS.contains(kind) {
                continue;
            }
            match (SyntaxKind::from_raw(kind), &child) {
                (Some(MACRO_EXPANSION | MACRO_EXPANSION_CONTENTS), SyntaxElement::Node(node)) => {
                    if !self.substitute_macro_into(sb, ranges, node, subst, nesting) {
                        return false;
                    }
                }
                (Some(MACRO_REFERENCE), SyntaxElement::Node(node)) => {
                    let name = RsMacroReference::cast(node.clone())
                        .and_then(|reference| reference.meta_var_identifier())
                        .map(|identifier| identifier.syntax().text())
                        .unwrap_or_default();
                    match subst.get_var(&name, nesting) {
                        VarLookupResult::Ok(value) => {
                            let parens_needed = matches!(
                                value.kind,
                                Some(FragmentKind::Expr | FragmentKind::Expr2021)
                            ) && !value
                                .element_type
                                .is_some_and(|ty| USELESS_PARENS_EXPRS.contains(ty.raw()));
                            if parens_needed {
                                sb.append("(");
                                sb.append(&value.value);
                                sb.append(")");
                            } else {
                                sb.safe_append_fragment(&value);
                            }
                            if let Some(offset) = value.offset_in_call_body
                                && !value.value.is_empty()
                            {
                                let dst_offset =
                                    sb.len() - value.value.len() - usize::from(parens_needed);
                                merge_add(
                                    ranges,
                                    MappedTextRange::new(
                                        offset,
                                        dst_offset as u32,
                                        value.value.len() as u32,
                                    ),
                                );
                            }
                        }
                        VarLookupResult::None => {
                            MacroExpansionMarks::SUBST_META_VAR_NOT_FOUND.hit();
                            sb.safe_append_str(&child.text());
                        }
                        VarLookupResult::Error => return true,
                    }
                }
                (Some(MACRO_EXPANSION_REFERENCE_GROUP), SyntaxElement::Node(node)) => {
                    let Some(group) = RsMacroExpansionReferenceGroup::cast(node.clone()) else {
                        continue;
                    };
                    let Some(contents) = group.macro_expansion_contents() else {
                        continue;
                    };
                    nesting.push(NestingState::default());
                    let separator = group
                        .macro_expansion_group_separator()
                        .map(|separator| separator.syntax().text())
                        .unwrap_or_default();

                    for i in 0..65536 {
                        let last_position = sb.len();
                        if !self.substitute_macro_into(
                            sb,
                            ranges,
                            contents.syntax(),
                            subst,
                            nesting,
                        ) {
                            return false;
                        }
                        let state = nesting.last_mut().expect("invariant: pushed above");
                        if state.at_the_end || !state.hit {
                            sb.delete(last_position, sb.len());
                            if i != 0 {
                                sb.delete(sb.len() - separator.len(), sb.len());
                            }
                            while ranges
                                .last()
                                .is_some_and(|range| range.dst_offset as usize >= sb.len())
                            {
                                ranges.pop();
                            }
                            break;
                        }
                        state.idx += 1;
                        state.hit = false;
                        sb.append(&separator);
                    }

                    nesting.pop();
                }
                _ => sb.safe_append_str(&child.text()),
            }
        }
        true
    }

    fn check_ranges(&self, call: &RsMacroCallData, expanded_text: &str, ranges: &RangeMap) {
        if !is_unit_test_mode() {
            return;
        }
        let MacroCallBody::FunctionLike { text: call_body } = &call.macro_body else {
            return;
        };

        for range in ranges.ranges() {
            let call_body_fragment =
                call_body.get(range.src_offset as usize..range.src_end_offset() as usize);
            let expanded_fragment =
                expanded_text.get(range.dst_offset as usize..range.dst_end_offset() as usize);
            assert!(
                call_body_fragment == expanded_fragment,
                "`{}` != `{}`",
                call_body_fragment.unwrap_or_default(),
                expanded_fragment.unwrap_or_default(),
            );
        }
    }
}

impl MacroExpander<RsDeclMacroData, DeclMacroExpansionError> for DeclMacroExpander {
    fn expand_macro_as_text_with_err(
        &self,
        db: &RoverDb,
        def: &RsDeclMacroData,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), DeclMacroExpansionError> {
        let MatchedPattern {
            case,
            mut subst,
            ranges: lowering_ranges,
        } = self.find_matching_pattern(db, def, call)?;
        let Some(macro_expansion) = case
            .macro_expansion()
            .and_then(|expansion| expansion.macro_expansion_contents())
        else {
            return Err(DeclMacroExpansionError::DefSyntax);
        };

        subst.variables.insert(
            SmolStr::new_static("crate"),
            MetaVarValue::Fragment(MetaVarValueFragment {
                value: MACRO_DOLLAR_CRATE_IDENTIFIER.to_owned(),
                kind: None,
                element_type: None,
                offset_in_call_body: None,
            }),
        );

        let (text, ranges) = self.substitute_macro(macro_expansion.syntax(), &subst)?;
        let ranges = lowering_ranges.map_all(&ranges);

        self.check_ranges(call, &text, &ranges);

        Ok((text, ranges))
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
        if s.is_empty() {
            return;
        }
        self.inner.push_str(s);
        self.last_fragment = None;
    }

    /// Ensures that the buffer ends (or `s` starts) with a whitespace and appends `s` to the
    /// buffer.
    fn safe_append_str(&mut self, s: &str) {
        let buffer_ends_with_non_space = self
            .inner
            .chars()
            .last()
            .is_some_and(|c| !c.is_whitespace());
        let s_starts_with_non_space = s.chars().next().is_some_and(|c| !c.is_whitespace());
        if buffer_ends_with_non_space && s_starts_with_non_space {
            self.inner.push(' ');
        }
        self.inner.push_str(s);
        self.last_fragment = None;
    }

    fn safe_append_fragment(&mut self, fragment: &MetaVarValueFragment) {
        let adjacent = self.last_fragment.as_ref().is_some_and(|last| {
            match (last.offset_in_call_body, fragment.offset_in_call_body) {
                (Some(last_offset), Some(offset)) => {
                    last_offset as usize + last.value.len() == offset as usize
                }
                _ => false,
            }
        });
        if adjacent {
            // Fragments were adjacent in the macro call body, so no whitespace is needed
            self.inner.push_str(&fragment.value);
        } else {
            self.safe_append_str(&fragment.value);
        }
        self.last_fragment = Some(fragment.clone());
    }

    fn delete(&mut self, start: usize, end: usize) {
        if start == end {
            return;
        }
        self.inner.replace_range(start..end, "");
        self.last_fragment = None;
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
        let result = self.match_partial(macro_call_body)?;
        if !macro_call_body.eof() {
            MacroExpansionMarks::FAIL_MATCH_PATTERN_BY_EXTRA_INPUT.hit();
            return err(MacroMatchingError::extra_input, macro_call_body);
        }
        Ok(result)
    }

    fn is_empty(&self) -> bool {
        self.pattern.is_empty()
    }

    fn match_partial(&self, macro_call_body: &mut PsiBuilder) -> MacroMatchingResult {
        check_canceled_current();
        let mut map = FxHashMap::default();

        for node in &self.pattern {
            match (SyntaxKind::from_raw(node.kind()), node) {
                (Some(MACRO_BINDING), SyntaxElement::Node(node)) => {
                    let binding = RsMacroBinding::cast(node.clone());
                    let Some(name) = binding
                        .as_ref()
                        .and_then(|binding| binding.meta_var_identifier())
                        .map(|identifier| identifier.syntax().text())
                    else {
                        return err(MacroMatchingError::pattern_syntax, macro_call_body);
                    };
                    let Some(fragment_specifier) =
                        binding.as_ref().and_then(|binding| binding.identifier())
                    else {
                        return err(MacroMatchingError::pattern_syntax, macro_call_body);
                    };
                    let Some(kind) = FragmentKind::from_string(fragment_specifier.text()) else {
                        return err(MacroMatchingError::pattern_syntax, macro_call_body);
                    };

                    let last_offset = macro_call_body.current_offset();
                    let parsed = kind.parse(macro_call_body);
                    if !parsed
                        || (last_offset == macro_call_body.current_offset()
                            && kind != FragmentKind::Vis)
                    {
                        MacroExpansionMarks::FAIL_MATCH_PATTERN_BY_BINDING_TYPE.hit();
                        return err(
                            |offset| MacroMatchingError::fragment_is_not_parsed(offset, name, kind),
                            macro_call_body,
                        );
                    }
                    let start = usize::from(last_offset);
                    let end = usize::from(macro_call_body.current_offset());
                    let text = macro_call_body.original_text()[start..end].to_owned();
                    let element_type = macro_call_body
                        .latest_done_marker()
                        .and_then(|marker| marker.token_type(macro_call_body))
                        .and_then(SyntaxKind::from_raw);
                    map.insert(
                        SmolStr::new(name),
                        MetaVarValue::Fragment(MetaVarValueFragment {
                            value: text,
                            kind: Some(kind),
                            element_type,
                            offset_in_call_body: Some(last_offset.into()),
                        }),
                    );
                }
                (Some(MACRO_BINDING_GROUP), SyntaxElement::Node(node)) => {
                    let Some(group) = RsMacroBindingGroup::cast(node.clone()) else {
                        return err(MacroMatchingError::pattern_syntax, macro_call_body);
                    };
                    let nesteds = self.match_group(&group, macro_call_body)?;
                    for (i, nested) in nesteds.iter().enumerate() {
                        for (key, value) in &nested.variables {
                            let entry = map
                                .entry(key.clone())
                                .or_insert_with(|| MetaVarValue::Group(Vec::new()));
                            let MetaVarValue::Group(group_values) = entry else {
                                return err(
                                    |offset| MacroMatchingError::nesting(offset, key.to_string()),
                                    macro_call_body,
                                );
                            };
                            while group_values.len() < i {
                                group_values.push(MetaVarValue::Group(Vec::new()));
                            }
                            group_values.push(value.clone());
                        }
                    }
                    if nesteds.is_empty() {
                        let vars = group
                            .syntax()
                            .descendants()
                            .filter_map(RsMacroBinding::cast)
                            .filter_map(|binding| binding.meta_var_identifier())
                            .map(|identifier| identifier.syntax().text());
                        for var in vars {
                            map.insert(SmolStr::new(var), MetaVarValue::EmptyGroup);
                        }
                    }
                }
                _ => {
                    if !macro_call_body.is_same_token(node) {
                        MacroExpansionMarks::FAIL_MATCH_PATTERN_BY_TOKEN.hit();
                        let offset = offset_in_call_body(macro_call_body);
                        let actual_token = macro_call_body.token_type().map(kind_name);
                        let actual_token_text = macro_call_body.token_text().map(str::to_owned);
                        return match (actual_token, actual_token_text) {
                            (Some(actual_token), Some(actual_token_text)) => {
                                Err(MacroMatchingError::unmatched_token(
                                    offset,
                                    kind_name(node.kind()),
                                    node.text(),
                                    actual_token,
                                    actual_token_text,
                                ))
                            }
                            _ => err(MacroMatchingError::end_of_input, macro_call_body),
                        };
                    }
                }
            }
        }
        Ok(MacroSubstitution { variables: map })
    }

    fn match_group(
        &self,
        group: &RsMacroBindingGroup,
        macro_call_body: &mut PsiBuilder,
    ) -> GroupMatchingResult {
        let mut groups = Vec::new();
        let Some(contents) = group.macro_pattern_contents() else {
            return err(MacroMatchingError::pattern_syntax, macro_call_body);
        };
        let pattern = MacroPattern::value_of(Some(&contents));
        if pattern.is_empty() {
            return err(MacroMatchingError::pattern_syntax, macro_call_body);
        }
        let separator = group
            .macro_binding_group_separator()
            .and_then(|separator| separator.syntax().first_child_or_token());
        macro_call_body.eof(); // skip whitespace
        let mut mark = macro_call_body.mark();

        loop {
            if macro_call_body.eof() {
                MacroExpansionMarks::GROUP_INPUT_END1.hit();
                mark.rollback_to(macro_call_body);
                break;
            }

            let last_offset = macro_call_body.current_offset();
            match pattern.match_partial(macro_call_body) {
                Ok(subst) => {
                    if macro_call_body.current_offset() == last_offset {
                        MacroExpansionMarks::GROUP_MATCHED_EMPTY_TT.hit();
                        return err(MacroMatchingError::empty_group, macro_call_body);
                    }
                    groups.push(subst);
                }
                Err(_) => {
                    MacroExpansionMarks::GROUP_INPUT_END2.hit();
                    mark.rollback_to(macro_call_body);
                    break;
                }
            }

            if macro_call_body.eof() {
                MacroExpansionMarks::GROUP_INPUT_END3.hit();
                // No need to roll the marker back: a group has just been parsed successfully
                break;
            }

            if group.q().is_some() {
                // `$(...)?` means "0 or 1 occurrences"
                MacroExpansionMarks::QUESTION_MARK_GROUP_END.hit();
                break;
            }

            mark.drop(macro_call_body);
            mark = macro_call_body.mark();

            if let Some(separator) = &separator
                && !macro_call_body.is_same_token(separator)
            {
                MacroExpansionMarks::FAIL_MATCH_GROUP_BY_SEPARATOR.hit();
                break;
            }
        }

        let is_expected_at_least_one = group.plus().is_some();
        if is_expected_at_least_one && groups.is_empty() {
            MacroExpansionMarks::FAIL_MATCH_GROUP_TOO_FEW_ELEMENTS.hit();
            return err(MacroMatchingError::too_few_group_elements, macro_call_body);
        }

        Ok(groups)
    }

    pub fn value_of(psi: Option<&RsMacroPatternContents>) -> MacroPattern {
        let pattern = psi
            .map(|psi| flatten(children_skip_whitespace_and_comments(psi.syntax())))
            .unwrap_or_default();
        MacroPattern { pattern }
    }
}

fn err<T, E>(ctor: impl FnOnce(i32) -> E, macro_call_body: &mut PsiBuilder) -> Result<T, E> {
    Err(ctor(offset_in_call_body(macro_call_body)))
}

fn offset_in_call_body(macro_call_body: &mut PsiBuilder) -> i32 {
    u32::from(macro_call_body.current_offset()) as i32
}

fn kind_name(kind: RawSyntaxKind) -> String {
    SyntaxKind::from_raw(kind)
        .map(|kind| kind.debug_name().to_owned())
        .unwrap_or_else(|| format!("{kind:?}"))
}

fn flatten(nodes: impl Iterator<Item = SyntaxElement>) -> Vec<SyntaxElement> {
    let mut result = Vec::new();
    for element in nodes {
        match element {
            SyntaxElement::Node(node)
                if matches!(
                    SyntaxKind::from_raw(node.kind()),
                    Some(MACRO_PATTERN | MACRO_PATTERN_CONTENTS)
                ) =>
            {
                result.extend(flatten(children_skip_whitespace_and_comments(&node)));
            }
            element => result.push(element),
        }
    }
    result
}

fn children_skip_whitespace_and_comments(node: &SyntaxNode) -> impl Iterator<Item = SyntaxElement> {
    node.children_with_tokens()
        .filter(|it| it.kind() != WHITE_SPACE.raw() && !RS_COMMENTS.contains(it.kind()))
}

fn macro_case_pattern(case: &RsMacroCase) -> MacroPattern {
    MacroPattern::value_of(
        case.macro_pattern()
            .and_then(|pattern| pattern.macro_pattern_contents())
            .as_ref(),
    )
}

const COMPARE_BY_TEXT_TOKES: TokenSet =
    token_set_of(&[IDENTIFIER, QUOTE_IDENTIFIER]).union(RS_LITERALS);

pub trait DeclMacroExpanderExt {
    /// Consumes the (possibly collapsed) current token if it is the same token as `node`.
    fn is_same_token(&mut self, node: &SyntaxElement) -> bool;
}

impl DeclMacroExpanderExt for PsiBuilder {
    fn is_same_token(&mut self, node: &SyntaxElement) -> bool {
        let (element_type, size) = match collapsed_token_type(self) {
            Some((kind, size)) => (Some(kind.raw()), size),
            None => (self.token_type(), 1),
        };
        let Some(element_type) = element_type else {
            return false;
        };
        let result = node.kind() == element_type
            && (!COMPARE_BY_TEXT_TOKES.contains(element_type)
                || self.next_token_text_count(&node.text()) == size as i32);
        if result {
            for _ in 0..size {
                self.advance_lexer();
            }
        }
        result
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

#[cfg(test)]
mod tests {
    use super::*;

    fn fragment(value: &str, offset: u32) -> MetaVarValueFragment {
        MetaVarValueFragment {
            value: value.to_owned(),
            kind: Some(FragmentKind::Ident),
            element_type: None,
            offset_in_call_body: Some(offset),
        }
    }

    #[test]
    fn get_var_walks_nested_groups() {
        let mut variables = FxHashMap::default();
        variables.insert(
            SmolStr::new("e"),
            MetaVarValue::Group(vec![
                MetaVarValue::Group(vec![MetaVarValue::Fragment(fragment("1", 0))]),
                MetaVarValue::EmptyGroup,
            ]),
        );
        let subst = MacroSubstitution { variables };

        let mut nesting = [NestingState::default(), NestingState::default()];
        assert!(
            matches!(subst.get_var("e", &mut nesting), VarLookupResult::Ok(f) if f.value == "1")
        );
        assert!(nesting.iter().all(|it| it.hit && !it.at_the_end));

        nesting[1].idx = 1;
        assert!(matches!(
            subst.get_var("e", &mut nesting),
            VarLookupResult::Error
        ));
        assert!(nesting[1].at_the_end);

        let mut nesting = [
            NestingState {
                idx: 1,
                ..NestingState::default()
            },
            NestingState::default(),
        ];
        assert!(matches!(
            subst.get_var("e", &mut nesting),
            VarLookupResult::Error
        ));
        assert!(nesting[1].at_the_end);

        assert!(matches!(
            subst.get_var("e", &mut []),
            VarLookupResult::Error
        ));
        assert!(matches!(subst.get_var("x", &mut []), VarLookupResult::None));
    }

    #[test]
    fn string_builder_separates_non_adjacent_fragments() {
        let mut sb = MacroStringBuilder::default();
        sb.safe_append_str("fn");
        sb.safe_append_fragment(&fragment("foo", 0));
        sb.safe_append_fragment(&fragment("bar", 3));
        sb.safe_append_fragment(&fragment("baz", 10));
        sb.append("(");
        sb.safe_append_str(" x");
        assert_eq!(sb.inner, "fn foobar baz( x");
        sb.delete(13, sb.len());
        assert_eq!(sb.inner, "fn foobar baz");
    }
}
