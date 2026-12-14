//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/parser/RustParserUtil.kt

use rover_base::bundle::RsBundle;

use crate::builder::{Binder, GREEDY_RIGHT_BINDER, Marker, Parser, PsiBuilder, TokenTextGetter};
use crate::generated::SyntaxKind::{self, *};
use crate::green::RawSyntaxKind;
use crate::lexer::{Lexer, RsLexer};
use crate::literal::MacroBraces;
use crate::parser::generated_parser;
use crate::parser::util::{UtilMarkerExt, UtilPsiBuilderExt};
use crate::token_set::TokenSet;
use crate::token_type::{RS_BLOCK_LIKE_EXPRESSIONS, RS_KEYWORDS, token_set_of};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PathParsingMode {
    /// Accepts paths like `Foo::<i32>`. Should be used to parse references to values.
    Value,
    /// Accepts paths like `Foo<i32>`, `Foo::<i32>`, `Fn(i32) -> i32` and `Fn::(i32) -> i32`.
    /// Should be used to parse type and trait references.
    Type,
    /// Accepts paths like `Foo`. Should be used to parse paths where type args cannot be
    /// specified: `use` items, macro calls, etc.
    NoTypeArgs,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TypeQualsMode {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StructLiteralsMode {
    On,
    Off,
}

/// Controls the difference between
///
/// ```text
/// // bit and
/// let _ = {1} & x;
/// ```
/// and
///
/// ```text
/// // two statements: block expression {1} and unary reference expression &x
/// {1} & x;
/// ```
///
/// See `Restrictions::RESTRICTION_STMT_EXPR` in libsyntax.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StmtMode {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RestrictedConstExprMode {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConditionMode {
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MacroCallParsingMode {
    Item,
    Block,
    Expr,
    Meta,
}

impl MacroCallParsingMode {
    pub fn attrs_and_vis(self) -> bool {
        matches!(
            self,
            MacroCallParsingMode::Block | MacroCallParsingMode::Expr
        )
    }

    pub fn semicolon(self) -> bool {
        matches!(
            self,
            MacroCallParsingMode::Item | MacroCallParsingMode::Block
        )
    }

    pub fn pin(self) -> bool {
        matches!(
            self,
            MacroCallParsingMode::Item | MacroCallParsingMode::Expr
        )
    }

    pub fn special_macros(self) -> SpecialMacroParsingMode {
        match self {
            MacroCallParsingMode::Item | MacroCallParsingMode::Expr => {
                SpecialMacroParsingMode::ParseAsSpecial
            }
            MacroCallParsingMode::Block => SpecialMacroParsingMode::Forbid,
            MacroCallParsingMode::Meta => SpecialMacroParsingMode::ParseAsUsual,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SpecialMacroParsingMode {
    Forbid,
    ParseAsSpecial,
    ParseAsUsual,
}

const fn make_bit_mask(bit: u32) -> u32 {
    1 << bit
}

const STRUCT_ALLOWED: u32 = make_bit_mask(1);
const TYPE_QUAL_ALLOWED: u32 = make_bit_mask(2);
const STMT_EXPR_MODE: u32 = make_bit_mask(3);

const PATH_MODE_VALUE: u32 = make_bit_mask(4);
const PATH_MODE_TYPE: u32 = make_bit_mask(5);
const PATH_MODE_NO_TYPE_ARGS: u32 = make_bit_mask(6);

const MACRO_BRACE_PARENS: u32 = make_bit_mask(7);
const MACRO_BRACE_BRACKS: u32 = make_bit_mask(8);
const MACRO_BRACE_BRACES: u32 = make_bit_mask(9);

const RESTRICTED_CONST_EXPR_MODE: u32 = make_bit_mask(10);
const CONDITION_MODE: u32 = make_bit_mask(11);
const TRAIT_BODY: u32 = make_bit_mask(12);

/// The parser flags every Rust [`PsiBuilder`] starts with.
pub const DEFAULT_FLAGS: u32 = STRUCT_ALLOWED | TYPE_QUAL_ALLOWED;

fn set_flag(flags: u32, flag: u32, mode: bool) -> u32 {
    if mode { flags | flag } else { flags & !flag }
}

fn is_set(flags: u32, flag: u32) -> bool {
    flags & flag != 0
}

fn set_path_mod(flags: u32, mode: PathParsingMode) -> u32 {
    let flag = match mode {
        PathParsingMode::Value => PATH_MODE_VALUE,
        PathParsingMode::Type => PATH_MODE_TYPE,
        PathParsingMode::NoTypeArgs => PATH_MODE_NO_TYPE_ARGS,
    };
    flags & !(PATH_MODE_VALUE | PATH_MODE_TYPE | PATH_MODE_NO_TYPE_ARGS) | flag
}

fn get_path_mod(flags: u32) -> Option<PathParsingMode> {
    if is_set(flags, PATH_MODE_VALUE) {
        Some(PathParsingMode::Value)
    } else if is_set(flags, PATH_MODE_TYPE) {
        Some(PathParsingMode::Type)
    } else if is_set(flags, PATH_MODE_NO_TYPE_ARGS) {
        Some(PathParsingMode::NoTypeArgs)
    } else {
        None
    }
}

fn set_macro_braces(flags: u32, mode: MacroBraces) -> u32 {
    let flag = match mode {
        MacroBraces::Parens => MACRO_BRACE_PARENS,
        MacroBraces::Bracks => MACRO_BRACE_BRACKS,
        MacroBraces::Braces => MACRO_BRACE_BRACES,
    };
    flags & !(MACRO_BRACE_PARENS | MACRO_BRACE_BRACKS | MACRO_BRACE_BRACES) | flag
}

fn get_macro_braces(flags: u32) -> Option<MacroBraces> {
    if is_set(flags, MACRO_BRACE_PARENS) {
        Some(MacroBraces::Parens)
    } else if is_set(flags, MACRO_BRACE_BRACKS) {
        Some(MacroBraces::Bracks)
    } else if is_set(flags, MACRO_BRACE_BRACES) {
        Some(MacroBraces::Braces)
    } else {
        None
    }
}

fn push_flag(b: &mut PsiBuilder, flag: u32, mode: bool) {
    let flags = set_flag(b.flags(), flag, mode);
    b.push_flags(flags);
}

/// Binds the comments directly preceding an element (without an empty line in between) to it.
/// Doc comments are always bound.
fn adjacent_line_comments(
    tokens: &[RawSyntaxKind],
    _at_stream_edge: bool,
    getter: &TokenTextGetter<'_>,
) -> usize {
    let mut candidate = tokens.len();
    for (index, &token) in tokens.iter().enumerate() {
        if token == OUTER_BLOCK_DOC_COMMENT.raw() || token == OUTER_EOL_DOC_COMMENT.raw() {
            candidate = candidate.min(index);
            break;
        }
        if token == EOL_COMMENT.raw() {
            candidate = candidate.min(index);
        }
        if token == WHITE_SPACE.raw() && getter.get(index).contains("\n\n") {
            candidate = tokens.len();
        }
    }
    candidate
}

pub static ADJACENT_LINE_COMMENTS: Binder = &adjacent_line_comments;

const LEFT_BRACES: TokenSet = token_set_of(&[LPAREN, LBRACE, LBRACK]);
const RIGHT_BRACES: TokenSet = token_set_of(&[RPAREN, RBRACE, RBRACK]);

fn token_type(b: &mut PsiBuilder) -> Option<SyntaxKind> {
    b.token_type().and_then(SyntaxKind::from_raw)
}

fn raw_lookup(b: &PsiBuilder, steps: i32) -> Option<SyntaxKind> {
    b.raw_lookup(steps).and_then(SyntaxKind::from_raw)
}

fn look_ahead(b: &PsiBuilder, steps: usize) -> Option<SyntaxKind> {
    b.look_ahead(steps).and_then(SyntaxKind::from_raw)
}

fn advance(b: &mut PsiBuilder, count: usize) {
    for _ in 0..count {
        b.advance_lexer();
    }
}

//
// Helpers
//

pub fn eof(b: &mut PsiBuilder, _level: i32) -> bool {
    b.eof()
}

pub fn check_struct_allowed(b: &mut PsiBuilder, _level: i32) -> bool {
    is_set(b.flags(), STRUCT_ALLOWED)
}

pub fn check_type_qual_allowed(b: &mut PsiBuilder, _level: i32) -> bool {
    is_set(b.flags(), TYPE_QUAL_ALLOWED)
}

pub fn check_brace_allowed(b: &mut PsiBuilder, level: i32) -> bool {
    token_type(b) != Some(LBRACE) || check_struct_allowed(b, level)
}

pub fn check_gt_allowed(b: &mut PsiBuilder, _level: i32) -> bool {
    !is_set(b.flags(), RESTRICTED_CONST_EXPR_MODE)
}

pub fn check_let_expr_allowed(b: &mut PsiBuilder, _level: i32) -> bool {
    is_set(b.flags(), CONDITION_MODE)
}

/// Runs `parser` with `flags`, restoring the previous flags afterwards.
fn with_flags(b: &mut PsiBuilder, level: i32, flags: u32, parser: Parser<'_>) -> bool {
    let old_flags = b.flags();
    b.set_flags(flags);
    let result = parser(b, level);
    b.set_flags(old_flags);
    result
}

/// Parses the members of a trait, where `final` is a modifier of items.
pub fn with_trait_body(b: &mut PsiBuilder, level: i32, parser: Parser<'_>) -> bool {
    let flags = set_flag(b.flags(), TRAIT_BODY, true);
    with_flags(b, level, flags, parser)
}

pub fn with_restricted_const_expr_mode(
    b: &mut PsiBuilder,
    level: i32,
    mode: RestrictedConstExprMode,
    parser: Parser<'_>,
) -> bool {
    let flags = set_flag(
        b.flags(),
        RESTRICTED_CONST_EXPR_MODE,
        mode == RestrictedConstExprMode::On,
    );
    with_flags(b, level, flags, parser)
}

pub fn with_condition_mode(
    b: &mut PsiBuilder,
    level: i32,
    mode: ConditionMode,
    parser: Parser<'_>,
) -> bool {
    let flags = set_flag(b.flags(), CONDITION_MODE, mode == ConditionMode::On);
    with_flags(b, level, flags, parser)
}

pub fn enter_block_expr(b: &mut PsiBuilder, level: i32, parser: Parser<'_>) -> bool {
    let flags = set_flag(b.flags(), RESTRICTED_CONST_EXPR_MODE, false);
    let flags = set_flag(flags, CONDITION_MODE, false);
    with_flags(b, level, flags, parser)
}

pub fn set_stmt_mode(b: &mut PsiBuilder, _level: i32, mode: StmtMode) -> bool {
    push_flag(b, STMT_EXPR_MODE, mode == StmtMode::On);
    true
}

pub fn set_lambda_expr_mode(b: &mut PsiBuilder, _level: i32) -> bool {
    let flags = set_flag(b.flags(), STMT_EXPR_MODE, false);
    let flags = set_flag(flags, CONDITION_MODE, false);
    b.push_flags(flags);
    true
}

pub fn reset_flags(b: &mut PsiBuilder, _level: i32) -> bool {
    b.pop_flags();
    true
}

pub fn expr_mode(
    b: &mut PsiBuilder,
    level: i32,
    struct_literals: StructLiteralsMode,
    stmt_mode: StmtMode,
    parser: Parser<'_>,
) -> bool {
    let flags = set_flag(
        b.flags(),
        STRUCT_ALLOWED,
        struct_literals == StructLiteralsMode::On,
    );
    let flags = set_flag(flags, STMT_EXPR_MODE, stmt_mode == StmtMode::On);
    with_flags(b, level, flags, parser)
}

pub fn is_complete_block_expr(b: &mut PsiBuilder, level: i32) -> bool {
    is_block(b, level) && is_set(b.flags(), STMT_EXPR_MODE)
}

pub fn is_incomplete_block_expr(b: &mut PsiBuilder, level: i32) -> bool {
    !is_complete_block_expr(b, level)
}

pub fn is_block(b: &mut PsiBuilder, _level: i32) -> bool {
    let Some(marker) = b.latest_done_marker() else {
        return false;
    };
    marker
        .token_type(b)
        .is_some_and(|kind| RS_BLOCK_LIKE_EXPRESSIONS.contains(kind))
        || is_braced_macro(b, marker)
}

pub fn path_mode(
    b: &mut PsiBuilder,
    level: i32,
    mode: PathParsingMode,
    type_quals_mode: TypeQualsMode,
    parser: Parser<'_>,
) -> bool {
    let old_flags = b.flags();
    let flags = set_path_mod(
        set_flag(
            old_flags,
            TYPE_QUAL_ALLOWED,
            type_quals_mode == TypeQualsMode::On,
        ),
        mode,
    );
    b.set_flags(flags);
    debug_assert_eq!(get_path_mod(b.flags()), Some(mode));

    // A hack that reduces the growth rate of `level`. This actually allows a deeper path nesting.
    let prev_path_frame_level = b
        .state
        .frames()
        .skip(1)
        .find(|frame| frame.element_type == Some(PATH.raw()))
        .map(|frame| frame.level);
    let next_level = match prev_path_frame_level {
        Some(prev_level) => (prev_level + 2).max(level - 9),
        None => level,
    };

    let result = parser(b, next_level);
    b.set_flags(old_flags);
    result
}

pub fn is_path_mode(b: &mut PsiBuilder, _level: i32, mode: PathParsingMode) -> bool {
    let current = get_path_mod(b.flags());
    if current.is_none() {
        tracing::error!("path parsing mode not set");
    }
    current == Some(mode)
}

/// `FLOAT_LITERAL` is never produced during lexing. We construct it during parsing from one or
/// several `INTEGER_LITERAL` tokens. We need this in order to support nested tuple fields
/// access syntax (see https://github.com/intellij-rust/intellij-rust/issues/6029).
///
/// Here we collapse these sequences of tokens:
/// 1. `INTEGER_LITERAL`, `DOT`, `INTEGER_LITERAL`. Like `0.0`
/// 2. `INTEGER_LITERAL`, `DOT` (but **not** `INTEGER_LITERAL`, `DOT`, `IDENTIFIER`). Like `0.`
/// 3. Single `INTEGER_LITERAL`, if it has float suffix (`f32`/`f64`) or scientific suffix
///    (`1e3`, `3e-4`)
pub fn parse_float_literal(b: &mut PsiBuilder, _level: i32) -> bool {
    match token_type(b) {
        Some(INTEGER_LITERAL) => {
            // Works with `0.0`, `0.`, but not `0.foo` (identifier is not accepted after `.`)
            if raw_lookup(b, 1) == Some(DOT) {
                let size = match raw_lookup(b, 2) {
                    Some(INTEGER_LITERAL | FLOAT_LITERAL) => Some(3),
                    Some(IDENTIFIER) => None,
                    _ => Some(2),
                };
                if let Some(size) = size {
                    let marker = b.mark();
                    advance(b, size);
                    marker.collapse(b, FLOAT_LITERAL.raw());
                    return true;
                }
            }
            // Works with floats without `.` like `1f32`, `1e3`, `3e-4`
            let is_float = b.token_text().is_some_and(|text| {
                (text.contains('f')
                    || (text.contains('e') || text.contains('E')) && !text.ends_with('e'))
                    && !text.starts_with("0x")
            });
            if is_float {
                b.remap_current_token(FLOAT_LITERAL.raw());
                b.advance_lexer();
            }
            is_float
        }
        // Can be already remapped
        Some(FLOAT_LITERAL) => {
            b.advance_lexer();
            true
        }
        _ => false,
    }
}

/// `!("union" identifier | "async" fn) identifier | self | super | 'Self' | crate`
pub fn parse_path_ident(b: &mut PsiBuilder, _level: i32) -> bool {
    let token_type = token_type(b);
    let result = match token_type {
        Some(SELF | SUPER | CSELF | CRATE) => true,
        Some(IDENTIFIER) => {
            let next = look_ahead(b, 1);
            let text = b.token_text().unwrap_or_default();
            !(text == "union" && next == Some(IDENTIFIER) || text == "async" && next == Some(FN))
        }
        _ => {
            // Records the error message
            let consumed = b.consume_token(IDENTIFIER.raw());
            debug_assert!(!consumed);
            false
        }
    };
    if result && let Some(token_type) = token_type {
        b.consume_token(token_type.raw());
    }
    result
}

pub fn unpaired_token(b: &mut PsiBuilder, _level: i32) -> bool {
    match token_type(b) {
        Some(LBRACE | RBRACE | LPAREN | RPAREN | LBRACK | RBRACK) | None => false,
        Some(_) => {
            match collapsed_token_type(b) {
                Some((token_type, size)) => {
                    let marker = b.mark();
                    advance(b, size);
                    marker.collapse(b, token_type.raw());
                }
                None => b.advance_lexer(),
            }
            true
        }
    }
}

pub fn macro_binding_group_separator_token(b: &mut PsiBuilder, level: i32) -> bool {
    match token_type(b) {
        Some(PLUS | MUL | Q) => false,
        _ => unpaired_token(b, level),
    }
}

pub fn macro_semicolon(b: &mut PsiBuilder, _level: i32) -> bool {
    let Some(marker) = b.latest_done_marker() else {
        return false;
    };
    b.eof();
    let end = marker.end_offset(b).raw() as usize;
    if end > 0 && b.original_text().as_bytes().get(end - 1) == Some(&b'}') {
        return true;
    }
    b.consume_token(SEMICOLON.raw())
}

pub fn macro_identifier(b: &mut PsiBuilder, _level: i32) -> bool {
    match b.token_type() {
        Some(kind)
            if kind == IDENTIFIER.raw()
                || kind == BOOL_LITERAL.raw()
                || RS_KEYWORDS.contains(kind) =>
        {
            b.advance_lexer();
            true
        }
        _ => false,
    }
}

pub fn path_or_trait_type(
    b: &mut PsiBuilder,
    level: i32,
    path_p: Parser<'_>,
    implicit_trait_type_p: Parser<'_>,
    trait_type_upper_p: Parser<'_>,
) -> bool {
    let path_or_trait_type = b.enter_section_simple();
    let polybound = b.enter_section_simple();
    let bound = b.enter_section_simple();
    let trait_ref = b.enter_section_simple();

    if !path_p(b, level) || b.next_token_is(EXCL.raw()) {
        // May be it is lifetime `'a` or `for<'a>` or `foo!()`
        b.exit_section_simple(trait_ref, None, false);
        b.exit_section_simple(bound, None, false);
        b.exit_section_simple(polybound, None, false);
        b.exit_section_simple(path_or_trait_type, None, false);
        return implicit_trait_type_p(b, level);
    }

    if !b.next_token_is(PLUS.raw()) {
        b.exit_section_simple(trait_ref, None, true);
        b.exit_section_simple(bound, None, true);
        b.exit_section_simple(polybound, None, true);
        b.exit_section_simple(path_or_trait_type, Some(PATH_TYPE.raw()), true);
        return true;
    }

    b.exit_section_simple(trait_ref, Some(TRAIT_REF.raw()), true);
    b.exit_section_simple(bound, Some(BOUND.raw()), true);
    b.exit_section_simple(polybound, Some(POLYBOUND.raw()), true);
    let result = trait_type_upper_p(b, level);
    b.exit_section_simple(path_or_trait_type, Some(TRAIT_TYPE.raw()), result);
    result
}

pub fn type_reference_or_assoc_type_binding(
    b: &mut PsiBuilder,
    level: i32,
    path_p: Parser<'_>,
    assoc_type_binding_upper_p: Parser<'_>,
    type_reference_p: Parser<'_>,
    trait_type_upper_p: Parser<'_>,
) -> bool {
    let is_dyn = match token_type(b) {
        Some(DYN) => true,
        Some(IDENTIFIER) => b.token_text() == Some("dyn") && look_ahead(b, 1) != Some(EXCL),
        _ => false,
    };
    if is_dyn {
        return type_reference_p(b, level);
    }

    let type_or_assoc = b.enter_section_simple();
    let polybound = b.enter_section_simple();
    let bound = b.enter_section_simple();
    let trait_ref = b.enter_section_simple();

    if !path_p(b, level) || b.next_token_is_fast(EXCL.raw()) {
        b.exit_section_simple(trait_ref, None, false);
        b.exit_section_simple(bound, None, false);
        b.exit_section_simple(polybound, None, false);
        b.exit_section_simple(type_or_assoc, None, false);
        return type_reference_p(b, level);
    }

    if b.next_token_is_fast(PLUS.raw()) {
        b.exit_section_simple(trait_ref, Some(TRAIT_REF.raw()), true);
        b.exit_section_simple(bound, Some(BOUND.raw()), true);
        b.exit_section_simple(polybound, Some(POLYBOUND.raw()), true);
        let result = trait_type_upper_p(b, level);
        b.exit_section_simple(type_or_assoc, Some(TRAIT_TYPE.raw()), result);
        return result;
    }

    b.exit_section_simple(trait_ref, None, true);
    b.exit_section_simple(bound, None, true);
    b.exit_section_simple(polybound, None, true);

    if !b.next_token_is_fast(EQ.raw()) && !b.next_token_is_fast(COLON.raw()) {
        b.exit_section_simple(type_or_assoc, Some(PATH_TYPE.raw()), true);
        return true;
    }

    let result = assoc_type_binding_upper_p(b, level);
    b.exit_section_simple(type_or_assoc, Some(ASSOC_TYPE_BINDING.raw()), result);
    result
}

type SpecialMacroParser = fn(&mut PsiBuilder, i32) -> bool;

/// The parser of the arguments of a built-in macro with special syntax and whether the macro
/// is an expression macro.
fn special_macro(name: &str) -> Option<(SpecialMacroParser, bool)> {
    let special: (SpecialMacroParser, bool) = match name {
        "dbg" => (generated_parser::expr_macro_argument, true),
        "format" | "format_args" | "format_args_nl" | "write" | "writeln" | "print" | "println"
        | "eprint" | "eprintln" | "panic" | "unimplemented" | "unreachable" | "todo" => {
            (generated_parser::format_macro_argument, true)
        }
        "assert" | "debug_assert" | "assert_eq" | "assert_ne" | "debug_assert_eq"
        | "debug_assert_ne" => (generated_parser::assert_macro_argument, true),
        "vec" => (generated_parser::vec_macro_argument, true),
        "include_str" | "include_bytes" => (generated_parser::include_macro_argument, true),
        "include" => (generated_parser::include_macro_argument, false),
        "concat" => (generated_parser::concat_macro_argument, true),
        "env" => (generated_parser::env_macro_argument, true),
        "asm" => (generated_parser::asm_macro_argument, true),
        _ => return None,
    };
    Some(special)
}

pub fn is_special_macro(name: &str) -> bool {
    special_macro(name).is_some()
}

fn is_special_expr_macro(name: &str) -> bool {
    special_macro(name).is_some_and(|(_, is_expr)| is_expr)
}

pub fn parse_macro_call(b: &mut PsiBuilder, level: i32, mode: MacroCallParsingMode) -> bool {
    if mode.attrs_and_vis() && !generated_parser::attrs_and_vis(b, level + 1) {
        return false;
    }

    if !generated_parser::path_without_type_args(b, level + 1) || !b.consume_token(EXCL.raw()) {
        return false;
    }

    let macro_name = get_macro_name(b, -2);
    if mode.special_macros() == SpecialMacroParsingMode::Forbid
        && macro_name.as_deref().is_some_and(is_special_expr_macro)
    {
        return false;
    }

    // foo! bar {}
    //      ^ this ident
    let has_ident = b.consume_token_fast(IDENTIFIER.raw());

    let brace_kind = token_type(b).and_then(MacroBraces::from_token);

    let special_parser = macro_name
        .as_deref()
        .filter(|_| mode.special_macros() == SpecialMacroParsingMode::ParseAsSpecial && !has_ident)
        .and_then(special_macro);
    if let (Some(brace_kind), Some((special_parser, _))) = (brace_kind, special_parser)
        && special_parser(b, level + 1)
    {
        if brace_kind.needs_semicolon() && mode.semicolon() && !b.consume_token(SEMICOLON.raw()) {
            let got = b.token_text().unwrap_or_default().to_owned();
            b.error(RsBundle::message("parsing.error.expected.got2", &[&got]));
            return mode.pin();
        }
        return true;
    }

    let Some(brace_kind) = brace_kind.filter(|_| parse_macro_argument_lazy(b, level + 1)) else {
        let got = b.token_text().unwrap_or_default().to_owned();
        b.error(RsBundle::message(
            "parsing.error.macro.argument.expected.got",
            &[&got],
        ));
        return mode.pin();
    };
    // `foo! {}.bar()` and `foo! {}?` in statement position are expressions, like in rustc.
    if mode == MacroCallParsingMode::Block
        && brace_kind == MacroBraces::Braces
        && matches!(token_type(b), Some(DOT | Q))
    {
        return false;
    }
    if brace_kind.needs_semicolon() && mode.semicolon() && !b.consume_token(SEMICOLON.raw()) {
        let got = b.token_text().unwrap_or_default().to_owned();
        b.error(RsBundle::message("parsing.error.expected.got", &[&got]));
        return mode.pin();
    }
    true
}

/// ```text
/// qualifier::foo ! ();
///            ^ this name
/// ```
fn get_macro_name(b: &PsiBuilder, name_token_index: i32) -> Option<String> {
    debug_assert!(
        name_token_index < 0,
        "`get_macro_name` assumes that path with macro name is already parsed and the name \
         token is behind of current position"
    );

    let mut steps = 0;
    let mut meaningful_steps = 0;
    while meaningful_steps > name_token_index {
        steps -= 1;
        let kind = b.raw_lookup(steps)?;
        if !b.is_whitespace_or_comment(kind) {
            meaningful_steps -= 1;
        }
    }

    (raw_lookup(b, steps) == Some(IDENTIFIER)).then(|| b.raw_lookup_text(steps).to_owned())
}

pub fn gtgteq_impl(b: &mut PsiBuilder, _level: i32) -> bool {
    collapse(b, GTGTEQ, &[GT, GT, EQ])
}

pub fn gtgt_impl(b: &mut PsiBuilder, _level: i32) -> bool {
    collapse(b, GTGT, &[GT, GT])
}

pub fn gteq_impl(b: &mut PsiBuilder, _level: i32) -> bool {
    collapse(b, GTEQ, &[GT, EQ])
}

pub fn ltlteq_impl(b: &mut PsiBuilder, _level: i32) -> bool {
    collapse(b, LTLTEQ, &[LT, LT, EQ])
}

pub fn ltlt_impl(b: &mut PsiBuilder, _level: i32) -> bool {
    collapse(b, LTLT, &[LT, LT])
}

pub fn lteq_impl(b: &mut PsiBuilder, _level: i32) -> bool {
    collapse(b, LTEQ, &[LT, EQ])
}

pub fn oror_impl(b: &mut PsiBuilder, _level: i32) -> bool {
    collapse(b, OROR, &[OR, OR])
}

pub fn andand_impl(b: &mut PsiBuilder, _level: i32) -> bool {
    collapse(b, ANDAND, &[AND, AND])
}

const DEFAULT_NEXT_ELEMENTS: TokenSet = token_set_of(&[EXCL]);
const ASYNC_NEXT_ELEMENTS: TokenSet = token_set_of(&[LBRACE, MOVE, OR]);
const TRY_NEXT_ELEMENTS: TokenSet = token_set_of(&[LBRACE]);
const SAFE_NEXT_ELEMENTS: TokenSet = token_set_of(&[FN, STATIC]);
const FINAL_NEXT_ELEMENTS: TokenSet = token_set_of(&[FN, CONST, UNSAFE, EXTERN, IDENTIFIER]);

fn not_in_default_next_elements(next: Option<RawSyntaxKind>) -> bool {
    next.is_none_or(|kind| !DEFAULT_NEXT_ELEMENTS.contains(kind))
}

pub fn default_keyword(b: &mut PsiBuilder, _level: i32) -> bool {
    contextual_keyword(b, "default", DEFAULT, not_in_default_next_elements)
}

pub fn final_keyword(b: &mut PsiBuilder, _level: i32) -> bool {
    is_set(b.flags(), TRAIT_BODY)
        && contextual_keyword(b, "final", FINAL, |next| {
            next.is_some_and(|kind| FINAL_NEXT_ELEMENTS.contains(kind))
        })
}

pub fn safe_keyword(b: &mut PsiBuilder, _level: i32) -> bool {
    contextual_keyword(b, "safe", SAFE, |next| {
        next.is_some_and(|kind| SAFE_NEXT_ELEMENTS.contains(kind))
    })
}

/// Whether the builder is at the `safe` or `unsafe` qualifier of a `static` item of an
/// `extern` block.
pub fn is_safety_qualified_static(b: &mut PsiBuilder) -> bool {
    let is_qualifier = match token_type(b) {
        Some(SAFE | UNSAFE) => true,
        Some(IDENTIFIER) => b.token_text() == Some("safe"),
        _ => false,
    };
    is_qualifier && look_ahead(b, 1) == Some(STATIC)
}

pub fn is_named_variadic(b: &mut PsiBuilder) -> bool {
    matches!(token_type(b), Some(IDENTIFIER | UNDERSCORE))
        && look_ahead(b, 1) == Some(COLON)
        && look_ahead(b, 2) == Some(DOTDOTDOT)
}

pub fn is_super_let(b: &mut PsiBuilder) -> bool {
    token_type(b) == Some(SUPER) && look_ahead(b, 1) == Some(LET)
}

pub fn union_keyword(b: &mut PsiBuilder, _level: i32) -> bool {
    contextual_keyword(b, "union", UNION, not_in_default_next_elements)
}

pub fn auto_keyword(b: &mut PsiBuilder, _level: i32) -> bool {
    contextual_keyword(b, "auto", AUTO, not_in_default_next_elements)
}

pub fn dyn_keyword(b: &mut PsiBuilder, _level: i32) -> bool {
    contextual_keyword(b, "dyn", DYN, not_in_default_next_elements)
}

pub fn async_keyword(b: &mut PsiBuilder, _level: i32) -> bool {
    contextual_keyword(b, "async", ASYNC, not_in_default_next_elements)
}

pub fn async_block_keyword(b: &mut PsiBuilder, _level: i32) -> bool {
    contextual_keyword(b, "async", ASYNC, |next| {
        next.is_some_and(|kind| ASYNC_NEXT_ELEMENTS.contains(kind))
    })
}

pub fn try_keyword(b: &mut PsiBuilder, _level: i32) -> bool {
    contextual_keyword(b, "try", TRY, |next| {
        next.is_some_and(|kind| TRY_NEXT_ELEMENTS.contains(kind))
    })
}

pub fn raw_keyword(b: &mut PsiBuilder, _level: i32) -> bool {
    contextual_keyword_with_rollback(b, "raw", RAW)
}

pub fn parse_second_plus_in_increment(b: &mut PsiBuilder, _level: i32) -> bool {
    no_white_space_before(b, PLUS)
}

pub fn parse_second_minus_in_decrement(b: &mut PsiBuilder, _level: i32) -> bool {
    no_white_space_before(b, MINUS)
}

fn no_white_space_before(b: &mut PsiBuilder, token: SyntaxKind) -> bool {
    if token_type(b) == Some(token) && raw_lookup(b, -1) == Some(token) {
        b.advance_lexer();
        true
    } else {
        false
    }
}

fn collapse(b: &mut PsiBuilder, token_type: SyntaxKind, parts: &[SyntaxKind]) -> bool {
    // We do not want whitespace between parts, so firstly we do raw lookup for each part,
    // and when we make sure that we have desired token, we consume and collapse it.
    let matches = parts
        .iter()
        .enumerate()
        .all(|(index, &part)| raw_lookup(b, index as i32) == Some(part));
    if !matches {
        return false;
    }
    let marker = b.mark();
    advance(b, parts.len());
    marker.collapse(b, token_type.raw());
    true
}

/// Collapses contextual tokens (like `&&`) to a single token.
pub fn collapsed_token_type(b: &mut PsiBuilder) -> Option<(SyntaxKind, usize)> {
    match token_type(b)? {
        GT => match raw_lookup(b, 1) {
            Some(GT) => match raw_lookup(b, 2) {
                Some(EQ) => Some((GTGTEQ, 3)),
                _ => Some((GTGT, 2)),
            },
            Some(EQ) => Some((GTEQ, 2)),
            _ => None,
        },
        LT => match raw_lookup(b, 1) {
            Some(LT) => match raw_lookup(b, 2) {
                Some(EQ) => Some((LTLTEQ, 3)),
                _ => Some((LTLT, 2)),
            },
            Some(EQ) => Some((LTEQ, 2)),
            _ => None,
        },
        OR => (raw_lookup(b, 1) == Some(OR)).then_some((OROR, 2)),
        AND => (raw_lookup(b, 1) == Some(AND)).then_some((ANDAND, 2)),
        // See `parse_float_literal`
        INTEGER_LITERAL => match raw_lookup(b, 1) {
            Some(DOT) => match raw_lookup(b, 2) {
                Some(INTEGER_LITERAL | FLOAT_LITERAL) => Some((FLOAT_LITERAL, 3)),
                Some(IDENTIFIER) => None,
                _ => Some((FLOAT_LITERAL, 2)),
            },
            _ => None,
        },
        _ => None,
    }
}

fn is_braced_macro(b: &PsiBuilder, marker: Marker) -> bool {
    if marker.token_type(b) != Some(MACRO_EXPR.raw()) {
        return false;
    }
    marker
        .text(b)
        .and_then(|text| text.chars().rfind(|&c| matches!(c, '}' | ']' | ')')))
        == Some('}')
}

fn contextual_keyword(
    b: &mut PsiBuilder,
    keyword: &str,
    element_type: SyntaxKind,
    next_element_predicate: impl Fn(Option<RawSyntaxKind>) -> bool,
) -> bool {
    // Tricky: the token can be already remapped by some previous rule that was backtracked
    let matches = match token_type(b) {
        Some(kind) if kind == element_type => true,
        Some(IDENTIFIER) => {
            b.token_text() == Some(keyword) && next_element_predicate(b.look_ahead(1))
        }
        _ => false,
    };
    if matches {
        b.remap_current_token(element_type.raw());
        b.advance_lexer();
    }
    matches
}

fn contextual_keyword_with_rollback(
    b: &mut PsiBuilder,
    keyword: &str,
    element_type: SyntaxKind,
) -> bool {
    if token_type(b) == Some(IDENTIFIER) && b.token_text() == Some(keyword) {
        let marker = b.mark();
        b.advance_lexer();
        marker.collapse(b, element_type.raw());
        return true;
    }
    false
}

pub(crate) fn parse_macro_argument_lazy(b: &mut PsiBuilder, level: i32) -> bool {
    parse_token_tree_lazy(b, level, MACRO_ARGUMENT)
}

pub fn parse_macro_body_lazy(b: &mut PsiBuilder, level: i32) -> bool {
    parse_token_tree_lazy(b, level, MACRO_BODY)
}

pub fn parse_token_tree_lazy(
    b: &mut PsiBuilder,
    _level: i32,
    token_type_to_collapse: SyntaxKind,
) -> bool {
    let Some(first_token) = token_type(b).filter(|&kind| LEFT_BRACES.contains(kind.raw())) else {
        return false;
    };
    let Some(braces) = MacroBraces::from_token(first_token) else {
        return false;
    };
    parse_block_lazy(b, first_token, braces.close_token(), token_type_to_collapse);
    true
}

pub fn has_proper_token_tree_brace_balance(text: &str) -> bool {
    let lexer = RsLexer::new(text);
    let Some(first_token) = lexer
        .token_type()
        .filter(|&kind| LEFT_BRACES.contains(kind.raw()))
    else {
        return false;
    };
    let Some(braces) = MacroBraces::from_token(first_token) else {
        return false;
    };
    has_proper_brace_balance(lexer, first_token, braces.close_token())
}

/// Checks that the text of `lexer` starts with `left_brace`, has balanced braces and ends with
/// the brace closing the first one, IntelliJ's `PsiBuilderUtil.hasProperBraceBalance`.
pub(crate) fn has_proper_brace_balance(
    mut lexer: RsLexer<'_>,
    left_brace: SyntaxKind,
    right_brace: SyntaxKind,
) -> bool {
    if lexer.token_type() != Some(left_brace) {
        return false;
    }
    lexer.advance();
    let mut balance = 1;
    loop {
        let Some(kind) = lexer.token_type() else {
            return balance == 0;
        };
        if balance == 0 {
            // The last brace is not the last token
            return false;
        }
        if kind == left_brace {
            balance += 1;
        } else if kind == right_brace {
            balance -= 1;
        }
        lexer.advance();
    }
}

/// Collapses the block delimited by `left_brace` and `right_brace` into a single lazily parsed
/// node of `code_block` kind, IntelliJ's `PsiBuilderUtil.parseBlockLazy`.
pub(crate) fn parse_block_lazy(
    b: &mut PsiBuilder,
    left_brace: SyntaxKind,
    right_brace: SyntaxKind,
    code_block: SyntaxKind,
) -> Option<Marker> {
    if token_type(b) != Some(left_brace) {
        return None;
    }
    let marker = b.mark();
    b.advance_lexer();
    let mut brace_count = 1;
    while brace_count > 0 && !b.eof() {
        let kind = token_type(b);
        if kind == Some(left_brace) {
            brace_count += 1;
        } else if kind == Some(right_brace) {
            brace_count -= 1;
        }
        b.advance_lexer();
    }
    marker.collapse(b, code_block.raw());
    if brace_count > 0 {
        marker.set_custom_edge_token_binders(b, None, Some(GREEDY_RIGHT_BINDER));
    }
    Some(marker)
}

pub fn parse_any_braces(b: &mut PsiBuilder, level: i32, param: Parser<'_>) -> bool {
    let Some(first_token) = token_type(b) else {
        return false;
    };
    if !LEFT_BRACES.contains(first_token.raw()) {
        return false;
    }
    let Some(left_brace) = MacroBraces::from_token(first_token) else {
        return false;
    };
    let pos = b.mark();
    b.advance_lexer(); // Consume '{' or '(' or '['
    with_root_brace(b, left_brace, |b, root_brace| {
        if !param(b, level + 1) {
            pos.rollback_to(b);
            return false;
        }

        let last_token = token_type(b);
        let Some(last_token) = last_token.filter(|&kind| RIGHT_BRACES.contains(kind.raw())) else {
            b.error(RsBundle::message(
                "parsing.error.expected2",
                &[&left_brace.close_text()],
            ));
            return pos.close(b, last_token.is_none());
        };

        let mut right_brace = MacroBraces::from_token(last_token);
        if right_brace == Some(left_brace) {
            b.advance_lexer(); // Consume '}' or ')' or ']'
        } else {
            b.error(RsBundle::message(
                "parsing.error.expected",
                &[&left_brace.close_text()],
            ));
            if left_brace == root_brace {
                // Recovery loop. Consume everything until `right_brace` is `left_brace`
                while right_brace != Some(left_brace) && !b.eof() {
                    b.advance_lexer();
                    let Some(kind) = token_type(b) else {
                        break;
                    };
                    right_brace = MacroBraces::from_token(kind);
                }
                b.advance_lexer();
            }
        }

        pos.drop(b);
        true
    })
}

/// Saves `current_brace` as the root brace if it is not set yet and passes the root brace to
/// `f`.
fn with_root_brace(
    b: &mut PsiBuilder,
    current_brace: MacroBraces,
    f: impl FnOnce(&mut PsiBuilder, MacroBraces) -> bool,
) -> bool {
    let old_flags = b.flags();
    let old_root_brace = get_macro_braces(old_flags);
    if old_root_brace.is_none() {
        b.set_flags(set_macro_braces(old_flags, current_brace));
    }
    let result = f(b, old_root_brace.unwrap_or(current_brace));
    b.set_flags(old_flags);
    result
}

pub fn parse_code_block_lazy(b: &mut PsiBuilder, _level: i32) -> bool {
    parse_block_lazy(b, LBRACE, RBRACE, BLOCK).is_some()
}

pub fn parse_simple_pat(b: &mut PsiBuilder) -> bool {
    generated_parser::simple_pat(b, 0)
}
