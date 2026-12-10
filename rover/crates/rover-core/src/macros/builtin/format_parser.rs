//! Format strings of format macros: the arguments their placeholders reference by name and the
//! identifiers they capture implicitly (`{count}`, `{count:?}`, `{value:width$}`).
//!
//! The format string of a call is found the same way for the standard library format macros
//! (`format!`, `println!`, `write!`, `panic!`, `assert!`, ...), whose arguments are parsed
//! specially, and for any other macro whose argument is a token tree: such a string literal is
//! a format string if the macro expands it into the format string of a format macro, or, when
//! the call is not expanded, if the macro is a well-known logging or error macro (`log::info!`,
//! `tracing::warn!`, `anyhow::bail!`, ...).

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use rover_base::text::{TextRange, TextSize};
use rover_cargo::project::workspace::Edition;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::escapes::parse_rust_string_characters;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsFormatMacroArg, RsLitExpr, RsMacroCall};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::lexer::get_rust_lexer_token_type;
use rover_syntax::literal::{RsLiteralKind, RsLiteralKindKind};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::token_type::{RS_COMMENTS, RS_IDENTIFIER_TOKENS};
use smol_str::SmolStr;

use crate::macros::rs_expanded_element::RsExpandedElementSyntaxTokenExt;
use crate::psi::attr_cache::AttrCache;
use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::{RsElementExt, RsMacroCallExt, RsPossibleMacroCallExt};
use crate::resolve::namespace::VALUES;

/// The macros with token tree arguments whose first standalone string literal is a format
/// string when they can't be expanded: the logging macros of `log` and `tracing`, the error
/// macros of `anyhow` and `eyre`, and `const_format_args!`.
const TOKEN_TREE_FORMAT_MACROS: &[&str] = &[
    "trace",
    "debug",
    "info",
    "warn",
    "error",
    "log",
    "event",
    "anyhow",
    "bail",
    "ensure",
    "eyre",
    "format_err",
    "const_format_args",
];

/// A named argument referenced by a placeholder of a format string.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct NamedReference {
    pub name: SmolStr,
    /// The range of the name in the tree of the string literal.
    pub range: TextRange,
}

/// An identifier captured by a format string: a named reference without a named argument.
pub type FormatCapture = NamedReference;

/// The named references of the placeholders of the string literal `literal`, in the order of
/// appearance. `None` if `literal` is not a string literal (byte and C string literals are not
/// format strings) or its placeholders have syntax errors.
pub fn named_references(literal: &SyntaxToken) -> Option<Vec<NamedReference>> {
    let kind = RsLiteralKind::from_syntax_token(literal)?;
    if kind.kind
        != (RsLiteralKindKind::String {
            is_byte: false,
            is_c_str: false,
        })
    {
        return None;
    }
    let value_range = kind.offsets()?.value?;
    let text = kind.raw_value()?;
    let (unescaped, source_map) = if kind.element_type == SyntaxKind::RAW_STRING_LITERAL {
        (text.to_owned(), (0..=text.len()).collect())
    } else {
        let (unescaped, source_map, _) = parse_rust_string_characters(text);
        (unescaped, source_map)
    };
    let start = literal.text_range().start() + value_range.start();
    let to_source = |offset: usize| start + TextSize::new(source_map[offset] as u32);
    Some(
        scan_format_string(&unescaped)?
            .into_iter()
            .map(|(name, range)| NamedReference {
                name: SmolStr::new(name),
                range: TextRange::new(to_source(range.start), to_source(range.end)),
            })
            .collect(),
    )
}

/// The identifiers the format string `literal` captures, if it is the format string of a
/// format macro call.
pub fn format_captures(db: &RoverDb, literal: &PsiNode<RsLitExpr>) -> Vec<FormatCapture> {
    let Some(token) = literal_token(&literal.syntax(db)) else {
        return Vec::new();
    };
    let Some(named_arguments) = format_string_named_arguments(db, &token) else {
        return Vec::new();
    };
    captures(&token, &named_arguments)
}

/// The format string literal of the format macro call `call` with the identifiers it
/// captures. Only the argument of the call is considered, not its expansion.
pub fn format_macro_captures(
    db: &RoverDb,
    call: &PsiNode<RsMacroCall>,
) -> Option<(PsiNode<RsLitExpr>, Vec<FormatCapture>)> {
    let syntax = call.syntax_node(db);
    let (literal, named_arguments) = if let Some(argument) = syntax.format_macro_argument() {
        special_format_string(db, call, argument.format_macro_arg_list())?
    } else if let Some(argument) = syntax.assert_macro_argument() {
        special_format_string(db, call, argument.format_macro_arg_list())?
    } else {
        let argument = syntax.macro_argument()?;
        if !TOKEN_TREE_FORMAT_MACROS.contains(&call.macro_name(db).as_str()) {
            return None;
        }
        token_tree_format_string(argument.syntax())?
    };
    let token = literal_token(literal.syntax())?;
    let captures = captures(&token, &named_arguments);
    Some((PsiNode::new(literal), captures))
}

/// The value the identifier `name` captured by a format string in `literal` refers to: the
/// local variable, constant, static or function named `name` in the scope of the literal.
pub fn resolve_format_capture(
    db: &RoverDb,
    literal: &PsiNode<RsLitExpr>,
    name: &str,
) -> Option<AnyRsElement> {
    literal.find_in_scope(db, name, VALUES)
}

fn literal_token(literal: &SyntaxNode) -> Option<SyntaxToken> {
    literal.first_token().filter(|token| {
        matches!(
            SyntaxKind::from_raw(token.kind()),
            Some(SyntaxKind::STRING_LITERAL | SyntaxKind::RAW_STRING_LITERAL)
        )
    })
}

fn captures(token: &SyntaxToken, named_arguments: &[SmolStr]) -> Vec<FormatCapture> {
    named_references(token)
        .unwrap_or_default()
        .into_iter()
        .filter(|reference| !named_arguments.contains(&reference.name))
        .filter(|reference| {
            get_rust_lexer_token_type(&reference.name)
                .is_some_and(|kind| RS_IDENTIFIER_TOKENS.contains(kind.raw()))
        })
        .collect()
}

/// The names of the named arguments of the format macro call whose format string is the
/// string literal `token`; `None` if `token` is not a format string.
fn format_string_named_arguments(db: &RoverDb, token: &SyntaxToken) -> Option<Vec<SmolStr>> {
    let literal = token.parent()?;
    let parent = literal.parent()?;
    match SyntaxKind::from_raw(parent.kind())? {
        SyntaxKind::FORMAT_MACRO_ARG => {
            let arguments = parent.parent()?;
            let call = PsiNode::new(RsMacroCall::cast(arguments.parent()?)?);
            let syntax = call.syntax_node(db);
            let (format_string, named_arguments) =
                if let Some(argument) = syntax.format_macro_argument() {
                    special_format_string(db, &call, argument.format_macro_arg_list())?
                } else {
                    let argument = syntax.assert_macro_argument()?;
                    special_format_string(db, &call, argument.format_macro_arg_list())?
                };
            (format_string.syntax() == &literal).then_some(named_arguments)
        }
        SyntaxKind::MACRO_ARGUMENT | SyntaxKind::MACRO_ARGUMENT_TT => {
            let call = literal
                .ancestors()
                .find(|node| node.kind() == SyntaxKind::MACRO_ARGUMENT.raw())?
                .parent()
                .and_then(RsMacroCall::cast)
                .map(PsiNode::new)?;
            if call.expansion(db).is_some() {
                let expanded = token.find_expansion_elements(db, &AttrCache::NoCache)?;
                return expanded
                    .iter()
                    .find_map(|it| format_string_named_arguments(db, it));
            }
            if !TOKEN_TREE_FORMAT_MACROS.contains(&call.macro_name(db).as_str()) {
                return None;
            }
            let (format_string, named_arguments) = token_tree_format_string(&parent)?;
            (format_string.syntax() == &literal).then_some(named_arguments)
        }
        _ => None,
    }
}

/// The format string and the names of the named arguments of a call of a standard library
/// format macro with the arguments `arguments`.
fn special_format_string(
    db: &RoverDb,
    call: &PsiNode<RsMacroCall>,
    arguments: impl Iterator<Item = RsFormatMacroArg>,
) -> Option<(RsLitExpr, Vec<SmolStr>)> {
    let name = call.macro_name(db);
    let position = match name.as_str() {
        "write" | "writeln" | "assert_eq" | "assert_ne" | "debug_assert_eq" | "debug_assert_ne" => {
            1
        }
        _ => 0,
    };
    let arguments: Vec<RsFormatMacroArg> = arguments.collect();
    let format_string = arguments.get(position)?;
    if format_string.eq().is_some() {
        return None;
    }
    let Some(RsExpr::LitExpr(literal)) = format_string.expr() else {
        return None;
    };
    // Before edition 2021, a single argument of `panic!`-like macros is a panic message
    // rather than a format string.
    let panics_with_message = matches!(
        name.as_str(),
        "panic" | "unreachable" | "assert" | "debug_assert"
    );
    if panics_with_message
        && arguments.len() == position + 1
        && call.containing_crate(db).edition() < Edition::Edition2021
    {
        return None;
    }
    let named_arguments = arguments[position + 1..]
        .iter()
        .filter(|argument| RsFormatMacroArg::eq(argument).is_some())
        .filter_map(argument_name)
        .collect();
    Some((literal, named_arguments))
}

/// The name of a named format macro argument (`name = expr`).
fn argument_name(argument: &RsFormatMacroArg) -> Option<SmolStr> {
    argument
        .syntax()
        .children_with_tokens()
        .find_map(|element| match element {
            SyntaxElement::Token(token) if RS_IDENTIFIER_TOKENS.contains(token.kind()) => {
                Some(SmolStr::new(token.text()))
            }
            _ => None,
        })
}

/// The format string of a call with the token tree `argument`: the first string literal that
/// is a whole argument (rather than the value of `target: "..."` or `name = "..."`), with the
/// names of the `name = value` arguments following it.
fn token_tree_format_string(argument: &SyntaxNode) -> Option<(RsLitExpr, Vec<SmolStr>)> {
    let elements: Vec<SyntaxElement> = argument
        .children_with_tokens()
        .filter(|it| it.kind() != SyntaxKind::WHITE_SPACE.raw() && !RS_COMMENTS.contains(it.kind()))
        .collect();
    let is_separator = |index: Option<usize>| {
        index
            .and_then(|index| elements.get(index))
            .is_none_or(|it| {
                it.kind() == SyntaxKind::COMMA.raw() || MACRO_BRACES.contains(&it.kind())
            })
    };
    let position = (0..elements.len()).find(|&index| {
        elements[index].kind() == SyntaxKind::LIT_EXPR.raw()
            && is_separator(index.checked_sub(1))
            && is_separator(Some(index + 1))
    })?;
    let literal = elements[position]
        .as_node()
        .cloned()
        .and_then(RsLitExpr::cast)?;
    let named_arguments = elements[position + 1..]
        .windows(3)
        .filter(|window| {
            window[0].kind() == SyntaxKind::COMMA.raw()
                && window[1].kind() == SyntaxKind::MACRO_BODY_IDENT.raw()
                && window[2].kind() == SyntaxKind::EQ.raw()
        })
        .filter_map(|window| {
            window[1]
                .as_node()
                .map(|ident| SmolStr::new(ident.text().to_string()))
        })
        .collect();
    Some((literal, named_arguments))
}

const MACRO_BRACES: [RawSyntaxKind; 6] = [
    SyntaxKind::LPAREN.raw(),
    SyntaxKind::RPAREN.raw(),
    SyntaxKind::LBRACK.raw(),
    SyntaxKind::RBRACK.raw(),
    SyntaxKind::LBRACE.raw(),
    SyntaxKind::RBRACE.raw(),
];

static FORMAT_PARSER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\{|\}\}|(\{([^}]*)\}?)|(\})").expect("invariant: the regex is valid")
});

/// The named references of the placeholders of `text` with the ranges of the names in `text`.
/// `None` if there are syntax errors in the placeholders.
pub fn scan_format_string(text: &str) -> Option<Vec<(String, Range<usize>)>> {
    let mut references = Vec::new();
    for captures in FORMAT_PARSER.captures_iter(text) {
        if captures.get(3).is_some() {
            return None;
        }
        let (Some(content), Some(inner)) = (captures.get(1), captures.get(2)) else {
            continue;
        };
        if !content.as_str().ends_with('}') {
            return None;
        }
        let spec = FormatSpec::parse(inner.as_str());
        if spec.len != inner.as_str().len() {
            return None;
        }
        for range in spec.referenced_ranges(inner.as_str()) {
            let name = &inner.as_str()[range.clone()];
            if name.parse::<i32>().is_err() {
                references.push((
                    name.to_owned(),
                    inner.start() + range.start..inner.start() + range.end,
                ));
            }
        }
    }
    Some(references)
}

/// The parts of the contents of a `{...}` placeholder, as byte ranges.
#[derive(Debug, Default)]
struct FormatSpec {
    /// The length of the matched prefix, including trailing whitespace.
    len: usize,
    id: Option<Range<usize>>,
    width: Option<Range<usize>>,
    precision: Option<Range<usize>>,
}

impl FormatSpec {
    /// Matches the following pattern (the argument is `[a-zA-Z_][\w+]*|\d+`) at the start of
    /// `text`:
    ///
    /// ```text
    /// ^(?<id>ARGUMENT)?
    /// (:
    ///     (.?[\^<>])?[+\-]?\#?
    ///     0?(?!\$)
    ///     (?<width>ARGUMENT\$|\d+)?
    ///     (\.(?<precision>ARGUMENT\$|\d+|\*)?)?
    ///     (?<type>\w?\??)?
    /// )?\s*
    /// ```
    fn parse(text: &str) -> FormatSpec {
        let mut spec = FormatSpec::default();
        let mut pos = 0;
        if let Some(end) = argument_end(text, 0) {
            spec.id = Some(0..end);
            pos = end;
        }
        if text[pos..].starts_with(':')
            && let Some(start) = spec_flags_end(text, pos + 1)
        {
            pos = start;
            if let Some(end) = argument_dollar_end(text, pos).or_else(|| digits_end(text, pos)) {
                spec.width = Some(pos..end);
                pos = end;
            }
            if text[pos..].starts_with('.') {
                pos += 1;
                let end = argument_dollar_end(text, pos)
                    .or_else(|| digits_end(text, pos))
                    .or_else(|| text[pos..].starts_with('*').then_some(pos + 1));
                if let Some(end) = end {
                    spec.precision = Some(pos..end);
                    pos = end;
                }
            }
            if text[pos..].starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_') {
                pos += 1;
            }
            if text[pos..].starts_with('?') {
                pos += 1;
            }
        }
        pos += text[pos..]
            .find(|c| !is_java_whitespace(c))
            .unwrap_or(text.len() - pos);
        spec.len = pos;
        spec
    }

    /// The ranges of the arguments the placeholder references explicitly: the id, and the
    /// width and precision if they are arguments rather than literal numbers.
    fn referenced_ranges(&self, text: &str) -> Vec<Range<usize>> {
        let specifiers = [&self.width, &self.precision]
            .into_iter()
            .flatten()
            .filter(|range| text[(*range).clone()].ends_with('$'))
            .map(|range| range.start..range.end - 1);
        self.id.iter().cloned().chain(specifiers).collect()
    }
}

/// Java's `\s`.
fn is_java_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r')
}

fn is_word(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// The end of `[a-zA-Z_][\w+]*|\d+` at `pos`.
fn argument_end(text: &str, pos: usize) -> Option<usize> {
    let rest = &text[pos..];
    if rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        let len = rest
            .find(|c: char| !(is_word(c) || c == '+'))
            .unwrap_or(rest.len());
        Some(pos + len)
    } else {
        digits_end(text, pos)
    }
}

/// The end of `\d+` at `pos`.
fn digits_end(text: &str, pos: usize) -> Option<usize> {
    let rest = &text[pos..];
    let len = rest
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(rest.len());
    (len > 0).then_some(pos + len)
}

/// The end of `ARGUMENT\$` at `pos`.
fn argument_dollar_end(text: &str, pos: usize) -> Option<usize> {
    let end = argument_end(text, pos)?;
    text[end..].starts_with('$').then_some(end + 1)
}

/// The end of `(.?[\^<>])?[+\-]?\#?0?(?!\$)` at `pos`, or `None` if it does not match.
/// Every optional part gives up its match if the next character would then be `$`, as in
/// backtracking regex engines.
fn spec_flags_end(text: &str, pos: usize) -> Option<usize> {
    fn optional(text: &str, pos: usize, accepts: impl Fn(char) -> bool) -> [Option<usize>; 2] {
        match text[pos..].chars().next() {
            Some(c) if accepts(c) => [Some(pos + c.len_utf8()), Some(pos)],
            _ => [Some(pos), None],
        }
    }
    let is_align = |c| matches!(c, '^' | '<' | '>');
    let is_line_terminator = |c| matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}');

    let mut aligns = Vec::new();
    let mut chars = text[pos..].chars();
    if let Some(fill) = chars.next().filter(|&c| !is_line_terminator(c)) {
        let after = pos + fill.len_utf8();
        if text[after..].starts_with(is_align) {
            aligns.push(after + 1);
        }
    }
    if text[pos..].starts_with(is_align) {
        aligns.push(pos + 1);
    }
    aligns.push(pos);

    for align in aligns {
        for sign in optional(text, align, |c| matches!(c, '+' | '-'))
            .into_iter()
            .flatten()
        {
            for hash in optional(text, sign, |c| c == '#').into_iter().flatten() {
                for zero in optional(text, hash, |c| c == '0').into_iter().flatten() {
                    if !text[zero..].starts_with('$') {
                        return Some(zero);
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use rover_syntax::parser::create_adapted_rust_psi_builder;
    use rover_syntax::parser::generated_parser;
    use rover_syntax::red::TreeOrigin;

    use super::*;

    fn names(text: &str) -> Option<Vec<(String, usize)>> {
        scan_format_string(text).map(|references| {
            references
                .into_iter()
                .map(|(name, range)| (name, range.start))
                .collect()
        })
    }

    #[test]
    fn scans_named_references() {
        assert_eq!(
            names("{foo} {bar:?}"),
            Some(vec![("foo".into(), 1), ("bar".into(), 7)])
        );
        assert_eq!(names("{{foo}} {0} {}"), Some(vec![]));
        assert_eq!(
            names("{:w$.p$} {x:>width$.*}"),
            Some(vec![
                ("w".into(), 2),
                ("p".into(), 5),
                ("x".into(), 10),
                ("width".into(), 13)
            ])
        );
        assert_eq!(names("{:5} {:.3} {:0$}"), Some(vec![]));
        assert_eq!(names("{:<$}"), None);
    }

    #[test]
    fn rejects_syntax_errors() {
        assert_eq!(names("{foo"), None);
        assert_eq!(names("foo}"), None);
        assert_eq!(names("{foo bar}"), None);
        assert_eq!(names("{foo:?x}"), None);
    }

    fn token_tree(body: &str) -> SyntaxNode {
        let mut builder = create_adapted_rust_psi_builder(body);
        assert!(generated_parser::macro_argument(&mut builder, 0));
        SyntaxNode::new_root(builder.build_tree(), TreeOrigin::synthetic())
    }

    fn token_tree_format(body: &str) -> Option<(String, Vec<SmolStr>)> {
        token_tree_format_string(&token_tree(body))
            .map(|(literal, named)| (literal.syntax().text().to_string(), named))
    }

    #[test]
    fn finds_format_string_in_token_trees() {
        assert_eq!(
            token_tree_format(r#"("a {x}", y = 1)"#),
            Some((r#""a {x}""#.into(), vec!["y".into()]))
        );
        assert_eq!(
            token_tree_format(r#"(target: "t", "a {x}")"#),
            Some((r#""a {x}""#.into(), vec![]))
        );
        assert_eq!(
            token_tree_format(r#"(Level::Info, name = "n", "a {x}", x = 1)"#),
            Some((r#""a {x}""#.into(), vec!["x".into()]))
        );
        assert_eq!(token_tree_format("(err)"), None);
    }

    #[test]
    fn maps_names_through_escapes() {
        let root = token_tree(r#"("\t{x} \u{41}{y:>w$}")"#);
        let token = root
            .descendants_with_tokens()
            .filter_map(SyntaxElement::into_token)
            .find(|it| it.kind() == SyntaxKind::STRING_LITERAL.raw())
            .unwrap();
        let text = root.text().to_string();
        let references: Vec<_> = named_references(&token)
            .unwrap()
            .into_iter()
            .map(|it| (it.name.to_string(), &text[std::ops::Range::from(it.range)]))
            .collect();
        assert_eq!(
            references,
            [("x".into(), "x"), ("y".into(), "y"), ("w".into(), "w")]
        );
    }
}
