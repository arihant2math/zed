//! Format string parsing shared by the format macro annotator and its quick fixes.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use rover_base::bundle::RsBundle;

use rover_base::text::{TextRange, TextSize};
use rover_core::psi::element::PsiNode;
use rover_core::resolve::KnownItems;
use rover_core::utils::rs_diagnostic::RsDiagnostic;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::escapes::parse_rust_string_characters;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsFormatMacroArg, RsLitExpr, RsTraitItem};
use rover_syntax::literal::{RsLitExprExt, RsLiteralKindKind};
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_type::RS_IDENTIFIER_TOKENS;
use smol_str::SmolStr;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ParameterMatchInfo {
    pub range: TextRange,
    pub text: SmolStr,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ParameterLookup {
    Named(SmolStr),
    Positional(usize),
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FormatParameter {
    pub match_info: ParameterMatchInfo,
    pub lookup: ParameterLookup,
    pub kind: FormatParameterKind,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum FormatParameterKind {
    /// A normal parameter which will be formatted.
    Value {
        type_str: SmolStr,
        type_range: TextRange,
    },
    /// A width or precision formatting specifier.
    Specifier { specifier: SmolStr },
}

impl FormatParameter {
    pub fn range(&self) -> TextRange {
        self.match_info.range
    }

    /// The formatting trait of a [`FormatParameterKind::Value`] parameter.
    pub fn type_(&self) -> Option<FormatTraitType> {
        match &self.kind {
            FormatParameterKind::Value { type_str, .. } => FormatTraitType::for_string(type_str),
            FormatParameterKind::Specifier { .. } => None,
        }
    }
}

impl std::fmt::Display for FormatParameter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.match_info.text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FormatTraitType {
    Display,
    Debug,
    Octal,
    LowerHex,
    UpperHex,
    Pointer,
    Binary,
    LowerExp,
    UpperExp,
}

impl FormatTraitType {
    pub const ALL: [FormatTraitType; 9] = [
        FormatTraitType::Display,
        FormatTraitType::Debug,
        FormatTraitType::Octal,
        FormatTraitType::LowerHex,
        FormatTraitType::UpperHex,
        FormatTraitType::Pointer,
        FormatTraitType::Binary,
        FormatTraitType::LowerExp,
        FormatTraitType::UpperExp,
    ];

    pub fn names(self) -> &'static [&'static str] {
        match self {
            FormatTraitType::Display => &[""],
            FormatTraitType::Debug => &["?", "x?", "X?"],
            FormatTraitType::Octal => &["o"],
            FormatTraitType::LowerHex => &["x"],
            FormatTraitType::UpperHex => &["X"],
            FormatTraitType::Pointer => &["p"],
            FormatTraitType::Binary => &["b"],
            FormatTraitType::LowerExp => &["e"],
            FormatTraitType::UpperExp => &["E"],
        }
    }

    pub fn resolve_trait(
        self,
        db: &RoverDb,
        known_items: &KnownItems,
    ) -> Option<PsiNode<RsTraitItem>> {
        match self {
            FormatTraitType::Display => known_items.display(db),
            FormatTraitType::Debug => known_items.debug(db),
            FormatTraitType::Octal => known_items.octal(db),
            FormatTraitType::LowerHex => known_items.lower_hex(db),
            FormatTraitType::UpperHex => known_items.upper_hex(db),
            FormatTraitType::Pointer => known_items.pointer(db),
            FormatTraitType::Binary => known_items.binary(db),
            FormatTraitType::LowerExp => known_items.lower_exp(db),
            FormatTraitType::UpperExp => known_items.upper_exp(db),
        }
    }

    pub fn for_string(name: &str) -> Option<FormatTraitType> {
        Self::ALL.into_iter().find(|it| it.names().contains(&name))
    }
}

/// A capture group of a regex match, in the coordinates of the unescaped format string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MatchGroup {
    pub range: Range<usize>,
    pub value: String,
}

/// The match of the format parameter grammar against the inner content of `{...}`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InnerContentMatch {
    pub range: Range<usize>,
    pub value: String,
    pub id: Option<MatchGroup>,
    pub width: Option<MatchGroup>,
    pub precision: Option<MatchGroup>,
    pub type_: Option<MatchGroup>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedParameter {
    /// The whole match and its numbered capture groups (`groups[0]` is the complete match).
    pub complete_match: Vec<Option<MatchGroup>>,
    pub inner_content_match: Option<InnerContentMatch>,
}

impl ParsedParameter {
    pub fn inner_content(&self) -> Option<&MatchGroup> {
        self.complete_match.get(2)?.as_ref()
    }

    pub fn range(&self) -> Range<usize> {
        self.complete_match[0]
            .as_ref()
            .map_or(0..0, |it| it.range.clone())
    }
}

#[derive(Debug, Clone)]
pub struct ParseContext {
    source_map: Vec<usize>,
    pub offset: TextSize,
    pub parameters: Vec<ParsedParameter>,
}

impl ParseContext {
    pub fn new(source_map: Vec<usize>, offset: TextSize, parameters: Vec<ParsedParameter>) -> Self {
        ParseContext {
            source_map,
            offset,
            parameters,
        }
    }

    /// The source range of `range` (shifted by `additional_offset`) of the unescaped format
    /// string.
    pub fn to_source_range(&self, range: Range<usize>, additional_offset: usize) -> TextRange {
        let start = self.source_map[range.start + additional_offset];
        let end = if range.is_empty() {
            start
        } else {
            self.source_map[range.end - 1 + additional_offset] + 1
        };
        TextRange::new(
            self.offset + TextSize::from(start as u32),
            self.offset + TextSize::from(end as u32),
        )
    }
}

#[derive(Debug, Clone)]
pub struct ErrorAnnotation {
    pub range: TextRange,
    pub error: String,
    pub is_trait_error: bool,
    pub diagnostic: Option<RsDiagnostic>,
}

impl ErrorAnnotation {
    fn new(range: TextRange, error: String) -> ErrorAnnotation {
        ErrorAnnotation {
            range,
            error,
            is_trait_error: false,
            diagnostic: None,
        }
    }
}

static FORMAT_PARSER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\{\{|\}\}|(\{([^}]*)\}?)|(\})").expect("invariant: the regex is valid")
});

pub fn parse_parameters(db: &RoverDb, format_str: &PsiNode<RsLitExpr>) -> Option<ParseContext> {
    let literal = format_str.try_syntax_node(db)?.kind()?;
    let RsLiteralKindKind::String { is_byte, is_c_str } = literal.kind else {
        return None;
    };
    if is_byte || is_c_str {
        return None;
    }

    let raw_text_range = literal.offsets()?.value?;
    let text = literal.raw_value()?;
    let (unescaped_text, source_map) = if literal.element_type == SyntaxKind::RAW_STRING_LITERAL {
        (text.to_owned(), (0..=text.len()).collect())
    } else {
        let (unescaped_text, source_map, _) = parse_rust_string_characters(text);
        (unescaped_text, source_map)
    };

    let parameters = FORMAT_PARSER
        .captures_iter(&unescaped_text)
        .map(|captures| {
            let complete_match: Vec<_> = captures
                .iter()
                .map(|group| {
                    group.map(|it| MatchGroup {
                        range: it.range(),
                        value: it.as_str().to_owned(),
                    })
                })
                .collect();
            let inner_content_match = complete_match[1].as_ref().map(|_| {
                let inner_content = complete_match[2]
                    .as_ref()
                    .expect("invariant: the inner content group matches the empty string");
                match_inner_content(&inner_content.value)
            });
            ParsedParameter {
                complete_match,
                inner_content_match,
            }
        })
        .collect();

    Some(ParseContext::new(
        source_map,
        format_str.text_range().start() + raw_text_range.start(),
        parameters,
    ))
}

/// Matches the format parameter grammar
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
///
/// where `ARGUMENT` is `([a-zA-Z_][\w+]*|\d+)`, against the start of `text`, choosing the same
/// match as a backtracking regex engine.
fn match_inner_content(text: &str) -> InnerContentMatch {
    let group = |range: Range<usize>| MatchGroup {
        value: text[range.clone()].to_owned(),
        range,
    };

    let mut end = 0;
    let id = match_argument(text, 0).map(|id_end| {
        end = id_end;
        group(0..id_end)
    });

    let mut width = None;
    let mut precision = None;
    let mut type_ = None;
    if text[end..].starts_with(':') {
        if let Some(flags_end) = match_flags(text, end + 1) {
            let mut pos = flags_end;
            if let Some(width_end) = match_count(text, pos, false) {
                width = Some(group(pos..width_end));
                pos = width_end;
            }
            if text[pos..].starts_with('.') {
                pos += 1;
                if let Some(precision_end) = match_count(text, pos, true) {
                    precision = Some(group(pos..precision_end));
                    pos = precision_end;
                }
            }
            let type_start = pos;
            if text[pos..].starts_with(is_word_char) {
                pos += 1;
            }
            if text[pos..].starts_with('?') {
                pos += 1;
            }
            type_ = Some(group(type_start..pos));
            end = pos;
        }
    }

    end += text[end..]
        .find(|c: char| !is_whitespace(c))
        .unwrap_or(text.len() - end);

    InnerContentMatch {
        range: 0..end,
        value: text[..end].to_owned(),
        id,
        width,
        precision,
        type_,
    }
}

/// Matches `(.?[\^<>])?[+\-]?\#?0?(?!\$)` at `start`, trying the alternatives in the order of
/// a backtracking regex engine. Returns the end of the match.
fn match_flags(text: &str, start: usize) -> Option<usize> {
    let optional = |pos: usize, pred: &dyn Fn(char) -> bool| -> Vec<usize> {
        match text[pos..].chars().next() {
            Some(c) if pred(c) => vec![pos + c.len_utf8(), pos],
            _ => vec![pos],
        }
    };
    let is_align = |c: char| matches!(c, '^' | '<' | '>');

    let mut fill_align = Vec::new();
    let mut chars = text[start..].chars();
    if let Some(fill) = chars.next().filter(|&c| !is_line_terminator(c))
        && chars.next().is_some_and(is_align)
    {
        fill_align.push(start + fill.len_utf8() + 1);
    }
    if text[start..].starts_with(is_align) {
        fill_align.push(start + 1);
    }
    fill_align.push(start);

    for pos in fill_align {
        for pos in optional(pos, &|c| matches!(c, '+' | '-')) {
            for pos in optional(pos, &|c| c == '#') {
                for pos in optional(pos, &|c| c == '0') {
                    if !text[pos..].starts_with('$') {
                        return Some(pos);
                    }
                }
            }
        }
    }
    None
}

/// Matches `[a-zA-Z_][\w+]*|\d+` at `start`. Returns the end of the match.
fn match_argument(text: &str, start: usize) -> Option<usize> {
    let rest = &text.as_bytes()[start..];
    let len = match rest.first()? {
        c if c.is_ascii_alphabetic() || *c == b'_' => {
            1 + rest[1..]
                .iter()
                .take_while(|&&c| is_word_char(c as char) || c == b'+')
                .count()
        }
        c if c.is_ascii_digit() => rest.iter().take_while(|c| c.is_ascii_digit()).count(),
        _ => return None,
    };
    Some(start + len)
}

/// Matches `ARGUMENT\$|\d+` (or `ARGUMENT\$|\d+|\*` if `asterisk`) at `start`. Returns the end
/// of the match.
fn match_count(text: &str, start: usize, asterisk: bool) -> Option<usize> {
    let bytes = text.as_bytes();
    if let Some(end) = match_argument(text, start)
        && bytes.get(end) == Some(&b'$')
    {
        return Some(end + 1);
    }
    let digits = bytes[start..]
        .iter()
        .take_while(|c| c.is_ascii_digit())
        .count();
    if digits > 0 {
        return Some(start + digits);
    }
    (asterisk && bytes.get(start) == Some(&b'*')).then_some(start + 1)
}

fn is_word_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_whitespace(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\x0B' | '\x0C' | '\r')
}

fn is_line_terminator(c: char) -> bool {
    matches!(c, '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}')
}

pub fn check_syntax_errors(ctx: &ParseContext) -> Vec<ErrorAnnotation> {
    let mut errors = Vec::new();

    for parameter in &ctx.parameters {
        let complete_match = &parameter.complete_match;
        let range = ctx.to_source_range(parameter.range(), 0);

        if complete_match[3].is_some() {
            errors.push(ErrorAnnotation::new(
                range,
                RsBundle::message("inspection.message.invalid.format.string.unmatched", &[]),
            ));
        }

        let (Some(inner_content), Some(inner_content_match)) =
            (parameter.inner_content(), &parameter.inner_content_match)
        else {
            continue;
        };
        if let Some(content) = &complete_match[1]
            && !content.value.ends_with('}')
        {
            // The last character of the valid part, or the opening brace if it is empty.
            let possible_end = inner_content.range.start + inner_content_match.value.len() - 1;
            errors.push(ErrorAnnotation::new(
                ctx.to_source_range(possible_end..possible_end + 1, 0),
                RsBundle::message(
                    "inspection.message.invalid.format.string.expected.if.you.intended.to.print.symbol.you.can.escape.it.using",
                    &[],
                ),
            ));
            continue;
        }

        let valid_parsed_end = inner_content_match.range.end;
        if valid_parsed_end != inner_content.value.len() {
            errors.push(ErrorAnnotation::new(
                ctx.to_source_range(
                    valid_parsed_end..inner_content.value.len(),
                    inner_content.range.start,
                ),
                RsBundle::message("inspection.message.invalid.format.string", &[]),
            ));
        }
    }
    errors
}

fn build_lookup(value: &str) -> ParameterLookup {
    match value.parse::<usize>() {
        Ok(position) => ParameterLookup::Positional(position),
        Err(_) => ParameterLookup::Named(value.into()),
    }
}

pub fn build_parameters(ctx: &ParseContext) -> Vec<FormatParameter> {
    let mut implicit_position_counter = 0;
    let mut next_position = || {
        let position = implicit_position_counter;
        implicit_position_counter += 1;
        ParameterLookup::Positional(position)
    };
    let mut parameters = Vec::new();

    for param in &ctx.parameters {
        let (Some(inner_content), Some(match_)) =
            (param.inner_content(), &param.inner_content_match)
        else {
            continue;
        };
        let inner_start = inner_content.range.start;
        if match_.value == "{{" || match_.value == "}}" {
            continue;
        }

        let precision = match_.precision.as_ref();
        let is_precision_asterisk = precision.is_some_and(|it| it.value == "*");
        let complete_text: SmolStr = param.complete_match[0]
            .as_ref()
            .map_or("", |it| it.value.as_str())
            .into();
        let value = |lookup: ParameterLookup, match_info: ParameterMatchInfo| {
            let (type_str, type_range) = match &match_.type_ {
                Some(type_) => (type_.value.as_str(), type_.range.clone()),
                None => ("", 0..1),
            };
            FormatParameter {
                match_info,
                lookup,
                kind: FormatParameterKind::Value {
                    type_str: type_str.into(),
                    type_range: ctx.to_source_range(type_range, inner_start),
                },
            }
        };
        let whole_match_info = || ParameterMatchInfo {
            range: ctx.to_source_range(param.range(), 0),
            text: complete_text.clone(),
        };

        let is_precision_value_first = match_.id.is_some();
        let main_parameter = match &match_.id {
            Some(id) => {
                let match_info = ParameterMatchInfo {
                    range: ctx.to_source_range(id.range.clone(), inner_start),
                    text: complete_text.clone(),
                };
                value(build_lookup(&id.value), match_info)
            }
            None if is_precision_asterisk => FormatParameter {
                match_info: whole_match_info(),
                lookup: next_position(),
                kind: FormatParameterKind::Specifier {
                    specifier: "precision".into(),
                },
            },
            None => value(next_position(), whole_match_info()),
        };
        parameters.push(main_parameter);

        for (specifier, group) in [("width", &match_.width), ("precision", &match_.precision)] {
            let Some(group) = group else { continue };
            if !group.value.ends_with('$') {
                continue;
            }
            parameters.push(FormatParameter {
                match_info: ParameterMatchInfo {
                    range: ctx.to_source_range(group.range.clone(), inner_start),
                    text: group.value.as_str().into(),
                },
                lookup: build_lookup(group.value.trim_end_matches('$')),
                kind: FormatParameterKind::Specifier {
                    specifier: specifier.into(),
                },
            });
        }

        if is_precision_asterisk {
            if is_precision_value_first {
                let precision = precision.expect("invariant: the precision is an asterisk");
                parameters.push(FormatParameter {
                    match_info: ParameterMatchInfo {
                        range: ctx.to_source_range(precision.range.clone(), inner_start),
                        text: precision.value.as_str().into(),
                    },
                    lookup: next_position(),
                    kind: FormatParameterKind::Specifier {
                        specifier: "precision".into(),
                    },
                });
            } else {
                parameters.push(value(next_position(), whole_match_info()));
            }
        }
    }
    parameters
}

pub trait ImplRsFormatMacroArgExt {
    fn name(&self, db: &RoverDb) -> Option<SmolStr>;
}

impl ImplRsFormatMacroArgExt for PsiNode<RsFormatMacroArg> {
    fn name(&self, db: &RoverDb) -> Option<SmolStr> {
        let argument = self.try_syntax_node(db)?;
        argument.eq()?;
        argument
            .syntax()
            .children_with_tokens()
            .find_map(|element| match element {
                SyntaxElement::Token(token) if RS_IDENTIFIER_TOKENS.contains(token.kind()) => {
                    Some(SmolStr::from(token.text()))
                }
                _ => None,
            })
    }
}
