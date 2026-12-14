//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/decl/DeclMacroExpander.kt

use std::sync::LazyLock;

use regex::Regex;
use rover_base::cancel::check_canceled_current;
use rover_base::openapiext::testmark::Testmark;
use rover_base::openapiext::utils::is_unit_test_mode;
use rover_cargo::project::workspace::Edition;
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
use rover_syntax::token_type::{
    RS_COMMENTS, RS_IDENTIFIER_TOKENS, RS_LITERALS, RS_REGULAR_COMMENTS, token_set_of,
};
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
    /// Walks the value of `name` down the repetitions being substituted, marking them as driven
    /// by `name`.
    fn walk(&self, name: &str, nesting: &mut [NestingState]) -> VarWalk<'_> {
        let Some(mut value) = self.variables.get(name) else {
            return VarWalk::None;
        };
        for state in nesting.iter_mut() {
            state.hit = true;
            value = match value {
                MetaVarValue::Fragment(_) => break,
                MetaVarValue::Group(nested) => match nested.get(state.idx) {
                    Some(nested) => nested,
                    None => {
                        state.at_the_end = true;
                        return VarWalk::End;
                    }
                },
                MetaVarValue::EmptyGroup => {
                    state.at_the_end = true;
                    return VarWalk::End;
                }
            };
        }
        VarWalk::Ok(value)
    }

    fn get_var(&self, name: &str, nesting: &mut [NestingState]) -> VarLookupResult {
        match self.walk(name, nesting) {
            VarWalk::Ok(MetaVarValue::Fragment(fragment)) => VarLookupResult::Ok(fragment.clone()),
            VarWalk::Ok(MetaVarValue::Group(_) | MetaVarValue::EmptyGroup) | VarWalk::End => {
                VarLookupResult::Error
            }
            VarWalk::None => VarLookupResult::None,
        }
    }

    /// `${count($name, depth)}`: the number of repetitions of `name` inside the current
    /// repetition, `depth` levels above the innermost one.
    fn count(
        &self,
        name: &str,
        depth: usize,
        nesting: &mut [NestingState],
    ) -> Result<usize, MetaVarExprError> {
        let value = self.variables.get(name).ok_or(MetaVarExprError::Invalid)?;
        let max_depth = value
            .depth()
            .saturating_sub(1)
            .saturating_sub(nesting.len());
        if depth > max_depth {
            return Err(MetaVarExprError::Invalid);
        }
        match self.walk(name, nesting) {
            VarWalk::Ok(MetaVarValue::Fragment(_)) | VarWalk::None => {
                Err(MetaVarExprError::Invalid)
            }
            VarWalk::Ok(value) => Ok(value.count(depth, max_depth)),
            VarWalk::End => Err(MetaVarExprError::RepetitionEnd),
        }
    }

    /// The number of iterations of the repetition with `contents` nested in the `outer`
    /// repetitions, determined by the first meta variable repeated by it.
    fn repetition_len(&self, contents: &SyntaxNode, outer: &[NestingState]) -> Option<usize> {
        contents
            .descendants()
            .filter_map(RsMacroReference::cast)
            .filter_map(|reference| reference.meta_var_identifier())
            .find_map(|identifier| {
                let mut value = self.variables.get(identifier.syntax().text().as_str())?;
                for state in outer {
                    value = match value {
                        MetaVarValue::Fragment(_) => return None,
                        MetaVarValue::Group(nested) => nested.get(state.idx)?,
                        MetaVarValue::EmptyGroup => return Some(0),
                    };
                }
                match value {
                    MetaVarValue::Fragment(_) => None,
                    MetaVarValue::Group(nested) => Some(nested.len()),
                    MetaVarValue::EmptyGroup => Some(0),
                }
            })
    }
}

enum VarWalk<'a> {
    Ok(&'a MetaVarValue),
    None,
    End,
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

impl MetaVarValue {
    /// The number of repetitions the value is nested in.
    fn depth(&self) -> usize {
        match self {
            MetaVarValue::Fragment(_) => 0,
            MetaVarValue::Group(nested) => {
                1 + nested.iter().map(MetaVarValue::depth).max().unwrap_or(0)
            }
            MetaVarValue::EmptyGroup => 1,
        }
    }

    fn count(&self, depth: usize, max_depth: usize) -> usize {
        match self {
            MetaVarValue::Fragment(_) => 1,
            MetaVarValue::Group(nested) if depth == max_depth => nested.len(),
            MetaVarValue::Group(nested) => nested
                .iter()
                .map(|value| value.count(depth + 1, max_depth))
                .sum(),
            MetaVarValue::EmptyGroup => 0,
        }
    }
}

/// The state of a repetition `$(...)*` being substituted. `contents` is the repeated part of the
/// macro expansion.
#[derive(Debug, Clone, Default)]
struct NestingState {
    idx: usize,
    hit: bool,
    at_the_end: bool,
    contents: Option<SyntaxNode>,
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
    pub const EXPANDER_VERSION: i32 = 22;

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
            match macro_case_pattern(&case).match_(&mut macro_call_body, def.edition) {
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

        let children: Vec<SyntaxElement> = root.children_with_tokens().collect();
        let mut i = 0;
        while let Some(child) = children.get(i) {
            i += 1;
            let kind = child.kind();
            if RS_REGULAR_COMMENTS.contains(kind) {
                continue;
            }
            match (SyntaxKind::from_raw(kind), child) {
                (Some(DOLLAR), SyntaxElement::Token(_)) => {
                    let next = children[i..]
                        .iter()
                        .position(is_significant)
                        .map(|offset| i + offset);
                    let Some(next) = next else {
                        sb.safe_append_str(&child.text());
                        continue;
                    };
                    match self.substitute_dollar_sequence(
                        sb,
                        ranges,
                        &children[next],
                        subst,
                        nesting,
                    ) {
                        DollarSequence::Substituted => i = next + 1,
                        DollarSequence::NotSpecial => sb.safe_append_str(&child.text()),
                        DollarSequence::RepetitionEnd => return true,
                        DollarSequence::Invalid => return false,
                    }
                }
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
                    nesting.push(NestingState {
                        contents: Some(contents.syntax().clone()),
                        ..NestingState::default()
                    });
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

    /// Substitutes the `$` escape sequence `$$`, or the meta variable expression `${...}`, whose
    /// part after the first `$` is `next`.
    fn substitute_dollar_sequence(
        &self,
        sb: &mut MacroStringBuilder,
        ranges: &mut Vec<MappedTextRange>,
        next: &SyntaxElement,
        subst: &MacroSubstitution,
        nesting: &mut Vec<NestingState>,
    ) -> DollarSequence {
        match (SyntaxKind::from_raw(next.kind()), next) {
            (Some(DOLLAR), SyntaxElement::Token(_)) => {
                sb.safe_append_str("$");
                DollarSequence::Substituted
            }
            (Some(MACRO_REFERENCE), SyntaxElement::Node(node)) => {
                let Some(identifier) =
                    RsMacroReference::cast(node.clone()).and_then(|it| it.meta_var_identifier())
                else {
                    return DollarSequence::Invalid;
                };
                sb.safe_append_str("$");
                sb.append(&identifier.syntax().text());
                DollarSequence::Substituted
            }
            (Some(MACRO_EXPANSION_REFERENCE_GROUP), SyntaxElement::Node(node)) => {
                sb.safe_append_str("$");
                for element in node.children_with_tokens().skip(1) {
                    match element {
                        SyntaxElement::Node(contents)
                            if contents.kind() == MACRO_EXPANSION_CONTENTS.raw() =>
                        {
                            if !self.substitute_macro_into(sb, ranges, &contents, subst, nesting) {
                                return DollarSequence::Invalid;
                            }
                        }
                        element if is_significant(&element) => sb.safe_append_str(&element.text()),
                        _ => {}
                    }
                }
                DollarSequence::Substituted
            }
            (Some(MACRO_EXPANSION), SyntaxElement::Node(node))
                if node
                    .first_child_or_token()
                    .is_some_and(|it| it.kind() == LBRACE.raw()) =>
            {
                let Some(expr) = MetaVarExpr::parse(node) else {
                    MacroExpansionMarks::INVALID_META_VAR_EXPR.hit();
                    return DollarSequence::Invalid;
                };
                match expr.evaluate(subst, nesting) {
                    Ok(text) => {
                        if !text.is_empty() {
                            sb.safe_append_str(&text);
                        }
                        DollarSequence::Substituted
                    }
                    Err(MetaVarExprError::RepetitionEnd) => DollarSequence::RepetitionEnd,
                    Err(MetaVarExprError::Invalid) => {
                        MacroExpansionMarks::INVALID_META_VAR_EXPR.hit();
                        DollarSequence::Invalid
                    }
                }
            }
            _ => DollarSequence::NotSpecial,
        }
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

enum DollarSequence {
    Substituted,
    NotSpecial,
    RepetitionEnd,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MetaVarExprError {
    /// A meta variable of the expression has no more values in the current repetition.
    RepetitionEnd,
    Invalid,
}

/// A meta variable expression `${...}` of a macro expansion (RFC 3086).
#[derive(Debug, Clone, PartialEq, Eq)]
enum MetaVarExpr {
    Count { name: String, depth: usize },
    Ignore(String),
    Index(usize),
    Len(usize),
    Concat(Vec<ConcatElement>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum ConcatElement {
    Ident(String),
    Literal(String),
    Var(String),
}

impl MetaVarExpr {
    /// Parses the `{...}` part of `${...}`.
    fn parse(braces: &SyntaxNode) -> Option<MetaVarExpr> {
        let [name, args] =
            <[SyntaxElement; 2]>::try_from(delimited_contents(braces, LBRACE, RBRACE)?).ok()?;
        if name.kind() != IDENTIFIER.raw() {
            return None;
        }
        let args = delimited_contents(args.as_node()?, LPAREN, RPAREN)?;
        let args = if args.is_empty() {
            Vec::new()
        } else {
            args.split(|it| it.kind() == COMMA.raw())
                .map(|arg| match arg {
                    [arg] => Some(arg.clone()),
                    _ => None,
                })
                .collect::<Option<Vec<_>>>()?
        };
        let expr = match (name.text().as_str(), args.as_slice()) {
            ("count", [var]) => MetaVarExpr::Count {
                name: meta_var_name(var)?,
                depth: 0,
            },
            ("count", [var, depth]) => MetaVarExpr::Count {
                name: meta_var_name(var)?,
                depth: depth_literal(depth)?,
            },
            ("ignore", [var]) => MetaVarExpr::Ignore(meta_var_name(var)?),
            ("index", []) => MetaVarExpr::Index(0),
            ("index", [depth]) => MetaVarExpr::Index(depth_literal(depth)?),
            ("len", []) => MetaVarExpr::Len(0),
            ("len", [depth]) => MetaVarExpr::Len(depth_literal(depth)?),
            ("concat", elements) if elements.len() >= 2 => MetaVarExpr::Concat(
                elements
                    .iter()
                    .map(ConcatElement::parse)
                    .collect::<Option<_>>()?,
            ),
            _ => return None,
        };
        Some(expr)
    }

    fn evaluate(
        &self,
        subst: &MacroSubstitution,
        nesting: &mut [NestingState],
    ) -> Result<String, MetaVarExprError> {
        match self {
            MetaVarExpr::Count { name, depth } => {
                Ok(subst.count(name, *depth, nesting)?.to_string())
            }
            MetaVarExpr::Ignore(name) => match subst.walk(name, nesting) {
                VarWalk::Ok(_) => Ok(String::new()),
                VarWalk::End => Err(MetaVarExprError::RepetitionEnd),
                VarWalk::None => Err(MetaVarExprError::Invalid),
            },
            MetaVarExpr::Index(depth) => {
                let state = repetition_at_depth(nesting, *depth)?;
                Ok(nesting[state].idx.to_string())
            }
            MetaVarExpr::Len(depth) => {
                let state = repetition_at_depth(nesting, *depth)?;
                let contents = nesting[state]
                    .contents
                    .as_ref()
                    .ok_or(MetaVarExprError::Invalid)?;
                subst
                    .repetition_len(contents, &nesting[..state])
                    .map(|len| len.to_string())
                    .ok_or(MetaVarExprError::Invalid)
            }
            MetaVarExpr::Concat(elements) => {
                let mut result = String::new();
                for element in elements {
                    let part = match element {
                        ConcatElement::Ident(text) => Some(text.clone()),
                        ConcatElement::Literal(text) => literal_value(text),
                        ConcatElement::Var(name) => match subst.get_var(name, nesting) {
                            VarLookupResult::Ok(fragment) => concat_fragment_value(&fragment.value),
                            VarLookupResult::Error => {
                                return Err(MetaVarExprError::RepetitionEnd);
                            }
                            VarLookupResult::None => None,
                        },
                    };
                    result.push_str(&part.ok_or(MetaVarExprError::Invalid)?);
                }
                if is_identifier(&result) {
                    Ok(result)
                } else {
                    Err(MetaVarExprError::Invalid)
                }
            }
        }
    }
}

impl ConcatElement {
    fn parse(element: &SyntaxElement) -> Option<ConcatElement> {
        match element {
            SyntaxElement::Node(_) => meta_var_name(element).map(ConcatElement::Var),
            SyntaxElement::Token(token) if RS_IDENTIFIER_TOKENS.contains(token.kind()) => {
                Some(ConcatElement::Ident(token.text().to_owned()))
            }
            SyntaxElement::Token(token) if RS_LITERALS.contains(token.kind()) => {
                Some(ConcatElement::Literal(token.text().to_owned()))
            }
            SyntaxElement::Token(_) => None,
        }
    }
}

/// The significant elements between the delimiters `open` and `close` of `node`.
fn delimited_contents(
    node: &SyntaxNode,
    open: SyntaxKind,
    close: SyntaxKind,
) -> Option<Vec<SyntaxElement>> {
    let mut elements = Vec::new();
    for element in node.children_with_tokens().filter(is_significant) {
        match element {
            SyntaxElement::Node(contents) if contents.kind() == MACRO_EXPANSION_CONTENTS.raw() => {
                elements.extend(contents.children_with_tokens().filter(is_significant));
            }
            element => elements.push(element),
        }
    }
    if elements.first()?.kind() != open.raw() || elements.last()?.kind() != close.raw() {
        return None;
    }
    if elements.len() < 2 {
        return None;
    }
    elements.pop();
    elements.remove(0);
    Some(elements)
}

fn meta_var_name(element: &SyntaxElement) -> Option<String> {
    let reference = RsMacroReference::cast(element.as_node()?.clone())?;
    Some(reference.meta_var_identifier()?.syntax().text())
}

fn depth_literal(element: &SyntaxElement) -> Option<usize> {
    if element.kind() != INTEGER_LITERAL.raw() {
        return None;
    }
    element.text().parse().ok()
}

/// The index in `nesting` of the repetition `depth` levels above the innermost one.
fn repetition_at_depth(nesting: &[NestingState], depth: usize) -> Result<usize, MetaVarExprError> {
    nesting
        .len()
        .checked_sub(depth + 1)
        .ok_or(MetaVarExprError::Invalid)
}

/// The value of a string, character or integer literal as a part of `${concat(...)}`.
fn literal_value(text: &str) -> Option<String> {
    let unquoted = text
        .strip_prefix('"')
        .and_then(|it| it.strip_suffix('"'))
        .or_else(|| text.strip_prefix('\'').and_then(|it| it.strip_suffix('\'')));
    match unquoted {
        Some(value) if !value.contains('\\') => Some(value.to_owned()),
        Some(_) => None,
        None if !text.is_empty() && text.bytes().all(|it| it.is_ascii_digit()) => {
            Some(text.to_owned())
        }
        None => None,
    }
}

fn concat_fragment_value(value: &str) -> Option<String> {
    let value = value.trim();
    let identifier = value.strip_prefix("r#").unwrap_or(value);
    if is_identifier(identifier) {
        Some(identifier.to_owned())
    } else {
        literal_value(value)
    }
}

fn is_identifier(text: &str) -> bool {
    let mut chars = text.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    text != "_"
        && (first == '_' || first.is_alphabetic())
        && chars.all(|c| c == '_' || c.is_alphanumeric())
}

fn is_significant(element: &SyntaxElement) -> bool {
    element.kind() != WHITE_SPACE.raw() && !RS_COMMENTS.contains(element.kind())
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

    pub fn match_(
        &self,
        macro_call_body: &mut PsiBuilder,
        edition: Edition,
    ) -> MacroMatchingResult {
        let result = self.match_partial(macro_call_body, edition)?;
        if !macro_call_body.eof() {
            MacroExpansionMarks::FAIL_MATCH_PATTERN_BY_EXTRA_INPUT.hit();
            return err(MacroMatchingError::extra_input, macro_call_body);
        }
        Ok(result)
    }

    fn is_empty(&self) -> bool {
        self.pattern.is_empty()
    }

    fn match_partial(
        &self,
        macro_call_body: &mut PsiBuilder,
        edition: Edition,
    ) -> MacroMatchingResult {
        check_canceled_current();
        let mut map = FxHashMap::default();

        let mut index = 0;
        while let Some(node) = self.pattern.get(index) {
            index += 1;
            if let Some(kind) = anonymous_binding_fragment(&self.pattern[index - 1..]) {
                match_fragment(macro_call_body, edition, "_", kind)?;
                index += 3;
                continue;
            }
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
                    let fragment = match_fragment(macro_call_body, edition, &name, kind)?;
                    map.insert(SmolStr::new(name), MetaVarValue::Fragment(fragment));
                }
                (Some(MACRO_BINDING_GROUP), SyntaxElement::Node(node)) => {
                    let Some(group) = RsMacroBindingGroup::cast(node.clone()) else {
                        return err(MacroMatchingError::pattern_syntax, macro_call_body);
                    };
                    let nesteds = self.match_group(&group, macro_call_body, edition)?;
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
        edition: Edition,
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
            match pattern.match_partial(macro_call_body, edition) {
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

/// Parses a fragment of kind `kind` for the binding `name` from the input.
fn match_fragment(
    macro_call_body: &mut PsiBuilder,
    edition: Edition,
    name: &str,
    kind: FragmentKind,
) -> Result<MetaVarValueFragment, MacroMatchingError> {
    let last_offset = macro_call_body.current_offset();
    let parsed = kind.parse_in_edition(macro_call_body, edition);
    if !parsed || (last_offset == macro_call_body.current_offset() && kind != FragmentKind::Vis) {
        MacroExpansionMarks::FAIL_MATCH_PATTERN_BY_BINDING_TYPE.hit();
        return err(
            |offset| MacroMatchingError::fragment_is_not_parsed(offset, name.to_owned(), kind),
            macro_call_body,
        );
    }
    let start = usize::from(last_offset);
    let end = usize::from(macro_call_body.current_offset());
    let element_type = macro_call_body
        .latest_done_marker()
        .and_then(|marker| marker.token_type(macro_call_body))
        .and_then(SyntaxKind::from_raw);
    Ok(MetaVarValueFragment {
        value: macro_call_body.original_text()[start..end].to_owned(),
        kind: Some(kind),
        element_type,
        offset_in_call_body: Some(last_offset.into()),
    })
}

/// The fragment kind of the `$_:kind` binding at the start of `pattern`, which matches a fragment
/// without binding it. `_` is not a metavariable identifier for the parser, so the binding is a
/// sequence of plain tokens.
fn anonymous_binding_fragment(pattern: &[SyntaxElement]) -> Option<FragmentKind> {
    let [dollar, underscore, colon, fragment, ..] = pattern else {
        return None;
    };
    if dollar.kind() != DOLLAR.raw()
        || underscore.kind() != UNDERSCORE.raw()
        || colon.kind() != COLON.raw()
        || fragment.kind() != IDENTIFIER.raw()
    {
        return None;
    }
    FragmentKind::from_string(fragment.as_token()?.text())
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
    node.children_with_tokens().filter(is_significant)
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
    pub const INVALID_META_VAR_EXPR: Testmark =
        Testmark::new("MacroExpansionMarks.InvalidMetaVarExpr");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::psi::rs_psi_factory::RsPsiFactory;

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

    fn meta_var_exprs(expansion: &str) -> Vec<Option<MetaVarExpr>> {
        let body = RsPsiFactory::new()
            .create_macro_body(&format!("{{ () => {{ {expansion} }} }}"))
            .expect("valid macro body");
        let contents = body
            .syntax()
            .descendants()
            .find(|it| it.kind() == MACRO_EXPANSION_CONTENTS.raw())
            .expect("expansion");
        let children: Vec<SyntaxElement> = contents
            .children_with_tokens()
            .filter(is_significant)
            .collect();
        children
            .windows(2)
            .filter(|pair| pair[0].kind() == DOLLAR.raw())
            .map(|pair| MetaVarExpr::parse(pair[1].as_node()?))
            .collect()
    }

    #[test]
    fn parse_meta_var_exprs() {
        assert_eq!(
            meta_var_exprs(
                "${count($x)} ${count($x, 1)} ${ignore($y)} ${index()} ${index(2)} ${len()} \
                 ${len(1)} ${concat(a, $x, \"b\", 1)}"
            ),
            vec![
                Some(MetaVarExpr::Count {
                    name: "x".to_owned(),
                    depth: 0
                }),
                Some(MetaVarExpr::Count {
                    name: "x".to_owned(),
                    depth: 1
                }),
                Some(MetaVarExpr::Ignore("y".to_owned())),
                Some(MetaVarExpr::Index(0)),
                Some(MetaVarExpr::Index(2)),
                Some(MetaVarExpr::Len(0)),
                Some(MetaVarExpr::Len(1)),
                Some(MetaVarExpr::Concat(vec![
                    ConcatElement::Ident("a".to_owned()),
                    ConcatElement::Var("x".to_owned()),
                    ConcatElement::Literal("\"b\"".to_owned()),
                    ConcatElement::Literal("1".to_owned()),
                ])),
            ]
        );
    }

    #[test]
    fn parse_invalid_meta_var_exprs() {
        assert_eq!(
            meta_var_exprs(
                "${count()} ${count(x)} ${count($x, $y)} ${index($x)} ${len(1, 2)} \
                 ${concat(a)} ${concat(a, -)} ${concat(a,, b)} ${foo($x)} ${count}"
            ),
            vec![None; 10]
        );
    }

    #[test]
    fn count_and_repetition_len() {
        let ident = |name: &str| MetaVarValue::Fragment(fragment(name, 0));
        let mut variables = FxHashMap::default();
        variables.insert(
            SmolStr::new("x"),
            MetaVarValue::Group(vec![
                MetaVarValue::Group(vec![ident("a"), ident("b"), ident("c")]),
                MetaVarValue::EmptyGroup,
                MetaVarValue::Group(vec![ident("d")]),
            ]),
        );
        let subst = MacroSubstitution { variables };

        assert_eq!(subst.count("x", 0, &mut []), Ok(4));
        assert_eq!(subst.count("x", 1, &mut []), Ok(3));
        assert_eq!(subst.count("x", 2, &mut []), Err(MetaVarExprError::Invalid));
        assert_eq!(subst.count("y", 0, &mut []), Err(MetaVarExprError::Invalid));

        let mut nesting = [NestingState::default()];
        assert_eq!(subst.count("x", 0, &mut nesting), Ok(3));
        assert!(nesting[0].hit);
        assert_eq!(
            subst.count("x", 1, &mut nesting),
            Err(MetaVarExprError::Invalid)
        );
        nesting[0].idx = 1;
        assert_eq!(subst.count("x", 0, &mut nesting), Ok(0));
        nesting[0].idx = 3;
        assert_eq!(
            subst.count("x", 0, &mut nesting),
            Err(MetaVarExprError::RepetitionEnd)
        );
        assert!(nesting[0].at_the_end);

        let mut nesting = [NestingState::default(), NestingState::default()];
        assert_eq!(
            subst.count("x", 0, &mut nesting),
            Err(MetaVarExprError::Invalid)
        );

        let body = RsPsiFactory::new()
            .create_macro_body("{ () => { $($($x)*)* } }")
            .expect("valid macro body");
        let inner = body
            .syntax()
            .descendants()
            .filter_map(RsMacroExpansionReferenceGroup::cast)
            .nth(1)
            .and_then(|group| group.macro_expansion_contents())
            .expect("inner repetition");
        let outer = |idx| {
            [NestingState {
                idx,
                ..NestingState::default()
            }]
        };
        assert_eq!(subst.repetition_len(inner.syntax(), &outer(0)), Some(3));
        assert_eq!(subst.repetition_len(inner.syntax(), &outer(1)), Some(0));
        assert_eq!(subst.repetition_len(inner.syntax(), &outer(2)), Some(1));
        assert_eq!(subst.repetition_len(inner.syntax(), &outer(3)), None);
    }

    #[test]
    fn concat_values() {
        assert_eq!(literal_value("\"abc\""), Some("abc".to_owned()));
        assert_eq!(literal_value("'c'"), Some("c".to_owned()));
        assert_eq!(literal_value("42"), Some("42".to_owned()));
        assert_eq!(literal_value("\"a\\nb\""), None);
        assert_eq!(literal_value("1.5"), None);
        assert_eq!(concat_fragment_value("r#type"), Some("type".to_owned()));
        assert_eq!(concat_fragment_value("\"x\""), Some("x".to_owned()));
        assert!(is_identifier("run_alpha"));
        assert!(is_identifier("_a1"));
        assert!(!is_identifier("_"));
        assert!(!is_identifier("1a"));
        assert!(!is_identifier("a-b"));
        assert!(!is_identifier(""));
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
