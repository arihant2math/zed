//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/builtin/BuiltinMacroExpander.kt

use std::fmt;
use std::ops::Range;
use std::sync::{LazyLock, Weak};

use regex::Regex;
use rover_cargo::cargo::cfg_options::{CfgOptions, CfgPredicate};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::escapes::parse_rust_string_characters;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsExpr, RsFormatMacroArgument};
use rover_syntax::lexer::{RsLexer, get_rust_lexer_token_type};
use rover_syntax::literal::{RsLitExprExt, RsLiteralKindKind};
use rover_syntax::parser::create_adapted_rust_psi_builder;
use rover_syntax::parser::generated_parser;
use rover_syntax::red::{SyntaxElement, SyntaxNode, TreeOrigin};
use rover_syntax::token_type::RS_IDENTIFIER_TOKENS;

use crate::crate_::CrateRef;
use crate::macros::docs_lowering::DocsLoweringExt;
use crate::macros::errors::BuiltinMacroExpansionError;
use crate::macros::{
    MacroCallBody, MacroExpander, MappedText, MutableMappedText, RangeMap, RsBuiltinMacroData,
    RsMacroCallData,
};
use crate::psi::ext::PsiElementSyntaxElementExt;

const BUILTIN_FORMAT_MACROS: [&str; 2] = ["format_args", "format_args_nl"];

/// A macro expander for built-in macros like `concat!()` and `stringify!()`
#[derive(Clone)]
pub struct BuiltinMacroExpander {
    pub db: Weak<RoverDb>,
    /// The crate the expanded calls belong to; its `cfg` options select the `cfg_select!` arm.
    crate_: Option<CrateRef>,
}

impl fmt::Debug for BuiltinMacroExpander {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BuiltinMacroExpander")
            .field("db", &self.db)
            .finish_non_exhaustive()
    }
}

impl BuiltinMacroExpander {
    pub const EXPANDER_VERSION: u32 = 3;

    pub fn new(db: Weak<RoverDb>) -> BuiltinMacroExpander {
        BuiltinMacroExpander { db, crate_: None }
    }

    pub fn with_crate(mut self, crate_: CrateRef) -> BuiltinMacroExpander {
        self.crate_ = Some(crate_);
        self
    }
}

impl MacroExpander<RsBuiltinMacroData, BuiltinMacroExpansionError> for BuiltinMacroExpander {
    fn expand_macro_as_text_with_err(
        &self,
        db: &RoverDb,
        def: &RsBuiltinMacroData,
        call: &RsMacroCallData,
    ) -> Result<(String, RangeMap), BuiltinMacroExpansionError> {
        let MacroCallBody::FunctionLike { text } = &call.macro_body else {
            return Err(BuiltinMacroExpansionError);
        };
        if def.name == "cfg_select" {
            let crate_ = self.crate_.as_ref().ok_or(BuiltinMacroExpansionError)?;
            let selected =
                expand_cfg_select(text, crate_.cfg_options()).ok_or(BuiltinMacroExpansionError)?;
            return Ok((selected.text, selected.ranges));
        }
        if !BUILTIN_FORMAT_MACROS.contains(&def.name.as_str()) {
            return Err(BuiltinMacroExpansionError);
        }
        let format_macro =
            parse_macro_body_as_format(db, text).ok_or(BuiltinMacroExpansionError)?;
        let result = handle_format_macro(def.name.as_str(), text, &format_macro)
            .ok_or(BuiltinMacroExpansionError)?;
        Ok((result.text, result.ranges))
    }
}

/// Expands `cfg_select! { predicate => { body } ... }` to the body of the first arm whose
/// predicate holds under `options`. The braces of the body are dropped; a body without braces
/// extends to the next top-level comma.
fn expand_cfg_select(text: &str, options: &CfgOptions) -> Option<MappedText> {
    let tokens: Vec<(SyntaxKind, Range<usize>)> = RsLexer::new(text)
        .map(|token| {
            let start = u32::from(token.range.start()) as usize;
            let end = u32::from(token.range.end()) as usize;
            (token.kind, start..end)
        })
        .filter(|(kind, _)| !kind.is_trivia())
        .collect();

    let mut pos = 0;
    while pos < tokens.len() {
        let arrow = tokens[pos..]
            .iter()
            .position(|(kind, _)| *kind == SyntaxKind::FAT_ARROW)?
            + pos;
        let predicate = &tokens[pos..arrow];
        let (first, last) = (predicate.first()?, predicate.last()?);
        let is_wildcard = matches!(predicate, [(SyntaxKind::UNDERSCORE, _)]);
        let enabled =
            is_wildcard || CfgPredicate::parse(&text[first.1.start..last.1.end])?.evaluate(options);

        let (body, next) = match tokens.get(arrow + 1)? {
            (SyntaxKind::LBRACE, open) => {
                let close = matching_brace(&tokens, arrow + 1)?;
                let body = open.end..tokens[close].1.start;
                let next = match tokens.get(close + 1) {
                    Some((SyntaxKind::COMMA, _)) => close + 2,
                    _ => close + 1,
                };
                (body, next)
            }
            (_, start) => {
                let end = top_level_comma(&tokens, arrow + 1).unwrap_or(tokens.len());
                if end == arrow + 1 {
                    return None;
                }
                (start.start..tokens[end - 1].1.end, end + 1)
            }
        };
        if enabled {
            return Some(MappedText::single(
                text[body.clone()].to_owned(),
                u32::try_from(body.start).ok()?,
            ));
        }
        pos = next;
    }
    None
}

/// The index of the token closing the brace at `open`.
fn matching_brace(tokens: &[(SyntaxKind, Range<usize>)], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, (kind, _)) in tokens.iter().enumerate().skip(open) {
        match kind {
            SyntaxKind::LBRACE | SyntaxKind::LPAREN | SyntaxKind::LBRACK => depth += 1,
            SyntaxKind::RBRACE | SyntaxKind::RPAREN | SyntaxKind::RBRACK => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// The index of the first comma at or after `start` that is not nested in brackets.
fn top_level_comma(tokens: &[(SyntaxKind, Range<usize>)], start: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (index, (kind, _)) in tokens.iter().enumerate().skip(start) {
        match kind {
            SyntaxKind::LBRACE | SyntaxKind::LPAREN | SyntaxKind::LBRACK => depth += 1,
            SyntaxKind::RBRACE | SyntaxKind::RPAREN | SyntaxKind::RBRACK => {
                depth = depth.saturating_sub(1)
            }
            SyntaxKind::COMMA if depth == 0 => return Some(index),
            _ => {}
        }
    }
    None
}

fn parse_macro_body_as_format(
    _db: &RoverDb,
    macro_body_text: &str,
) -> Option<RsFormatMacroArgument> {
    let text = format!("({macro_body_text})");
    let (mut builder, _) =
        create_adapted_rust_psi_builder(&text).lower_doc_comments_to_adapted_psi_builder();
    if !generated_parser::format_macro_argument(&mut builder, 0) {
        return None;
    }
    let root = SyntaxNode::new_root(builder.build_tree(), TreeOrigin::synthetic());
    RsFormatMacroArgument::cast(root)
}

fn handle_format_macro(
    macro_name: &str,
    macro_text: &str,
    format: &RsFormatMacroArgument,
) -> Option<MappedText> {
    let Some(RsExpr::LitExpr(format_str)) = format.format_macro_arg_list().next()?.expr() else {
        return None;
    };

    let references = parse_named_references(&format_str)?;

    let named_arguments: Vec<String> = format
        .format_macro_arg_list()
        .filter_map(|argument| argument_name(argument.syntax()))
        .collect();

    let mut macro_builder = MutableMappedText::new(macro_text.len() * 2);
    macro_builder.append_unmapped(&format!("{macro_name}!("));
    macro_builder.append_mapped(macro_text, 0);

    let ends_with_comma = format
        .syntax()
        .last_child_or_token()
        .and_then(|last| last.get_prev_non_comment_sibling())
        .is_some_and(|prev| prev.kind() == SyntaxKind::COMMA.raw());

    let mut has_changes = false;
    for reference in &references {
        let is_identifier = get_rust_lexer_token_type(&reference.name)
            .is_some_and(|kind| RS_IDENTIFIER_TOKENS.contains(kind.raw()));
        if !is_identifier {
            return None;
        }
        if !named_arguments.contains(&reference.name) {
            // Candidate for implicit argument. We subtract 1 because `(` was added to the
            // beginning of the format so that it could be parsed.
            add_implicit_argument(
                &mut macro_builder,
                ends_with_comma,
                &reference.name,
                reference.offset - 1,
            );
            has_changes = true;
        }
    }

    if !has_changes {
        return None;
    }

    macro_builder.append_unmapped(")");
    Some(macro_builder.into_mapped_text())
}

fn add_implicit_argument(
    macro_builder: &mut MutableMappedText,
    ends_with_comma: bool,
    name: &str,
    offset: u32,
) {
    // Make sure that we have ', ' at the end before we add the new argument
    if !ends_with_comma {
        macro_builder.append_unmapped(", ");
    } else if !macro_builder.text().ends_with(' ') {
        macro_builder.append_unmapped(" ");
    }
    macro_builder.append_unmapped(&format!("{name} = "));
    macro_builder.append_mapped(name, offset);
}

/// The name of a named format macro argument (`name = expr`).
fn argument_name(argument: &SyntaxNode) -> Option<String> {
    let has_eq = argument
        .children_with_tokens()
        .any(|element| element.kind() == SyntaxKind::EQ.raw());
    if !has_eq {
        return None;
    }
    argument
        .children_with_tokens()
        .find_map(|element| match element {
            SyntaxElement::Token(token) if RS_IDENTIFIER_TOKENS.contains(token.kind()) => {
                Some(token.text().to_owned())
            }
            _ => None,
        })
}

/// A reference to a named argument (`{name}`, `{:width$}`, ...) from a format string.
struct NamedReference {
    name: String,
    /// The offset of the name in the text of the tree containing the format string.
    offset: u32,
}

/// The named arguments referenced by the format string literal, in the order of appearance.
/// `None` if it is not a plain string literal or has syntax errors.
fn parse_named_references(
    format_str: &rover_syntax::generated::nodes::RsLitExpr,
) -> Option<Vec<NamedReference>> {
    let literal = format_str.kind()?;
    let RsLiteralKindKind::String { is_byte, is_c_str } = literal.kind else {
        return None;
    };
    if is_byte || is_c_str {
        return None;
    }

    let value_range = literal.offsets()?.value?;
    let text = literal.raw_value()?;
    let (unescaped, source_map) = if literal.element_type == SyntaxKind::RAW_STRING_LITERAL {
        (text.to_owned(), (0..text.len()).collect())
    } else {
        let (unescaped, source_map, _) = parse_rust_string_characters(text);
        (unescaped, source_map)
    };
    let offset = format_str.syntax().text_range().start().raw() + value_range.start().raw();

    let references = scan_format_string(&unescaped)?;
    Some(
        references
            .into_iter()
            .map(|(name, start)| NamedReference {
                name,
                offset: offset + source_map[start] as u32,
            })
            .collect(),
    )
}

static FORMAT_PARSER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\{|\}\}|(\{([^}]*)\}?)|(\})").expect("invariant: the regex is valid")
});

/// The named references of the placeholders of `text` with the offsets of the names in `text`.
/// `None` if there are syntax errors in the placeholders.
fn scan_format_string(text: &str) -> Option<Vec<(String, usize)>> {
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
                references.push((name.to_owned(), inner.start() + range.start));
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

    use super::*;

    fn expand(name: &str, body: &str) -> Option<String> {
        let mut builder = create_adapted_rust_psi_builder(&format!("({body})"));
        assert!(generated_parser::format_macro_argument(&mut builder, 0));
        let root = SyntaxNode::new_root(builder.build_tree(), TreeOrigin::synthetic());
        let format = RsFormatMacroArgument::cast(root)?;
        handle_format_macro(name, body, &format).map(|mapped| mapped.text)
    }

    fn names(text: &str) -> Option<Vec<(String, usize)>> {
        scan_format_string(text)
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

    #[test]
    fn adds_implicit_arguments() {
        assert_eq!(
            expand("format_args", r#""{x}""#).as_deref(),
            Some(r#"format_args!("{x}", x = x)"#)
        );
        assert_eq!(
            expand("format_args", r#""{x}", y"#).as_deref(),
            Some(r#"format_args!("{x}", y, x = x)"#)
        );
        assert_eq!(
            expand("format_args", r#""{x} {x}""#).as_deref(),
            Some(r#"format_args!("{x} {x}", x = x, x = x)"#)
        );
    }

    #[test]
    fn keeps_explicit_arguments() {
        assert_eq!(expand("format_args", r#""{x}", x = 1"#), None);
        assert_eq!(expand("format_args", r#""{}", 1"#), None);
        assert_eq!(expand("format_args", r#"b"{x}""#), None);
        assert_eq!(expand("format_args", "1"), None);
    }

    fn select(body: &str) -> Option<String> {
        let options = CfgOptions::parse(&["unix", "target_os=\"linux\""]);
        expand_cfg_select(body, &options).map(|mapped| mapped.text)
    }

    #[test]
    fn selects_first_enabled_arm() {
        let body = r#"
            windows => { mod win; }
            all(unix, target_os = "linux") => { mod linux; mod unix; }
            _ => { mod other; }
        "#;
        assert_eq!(select(body).as_deref(), Some(" mod linux; mod unix; "));
    }

    #[test]
    fn selects_wildcard_and_expression_arms() {
        assert_eq!(
            select(r#"windows => 1, not(unix) => 2, _ => f(1, 2)"#).as_deref(),
            Some("f(1, 2)")
        );
        assert_eq!(select("windows => {}"), None);
    }
}
