//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/RsDocLinkDestinationParser.kt

use crate::generated::SyntaxKind::DOC_DATA;
use crate::green::{GreenElement, GreenToken};

/// Parses the text of a Rust path (IntelliJ's `RustParser.TypePathGenericArgs`) into the
/// elements covering it, `None` if it is not an error-free path.
pub type RsPathParser<'p> = &'p dyn Fn(&str) -> Option<Vec<GreenElement>>;

/// `fn@mod1::mod2::func#anchor`
/// ```text
///  ~~~ prefix         ~~~~~~~ suffix
///     ~~~~~~~~~~~~~~~~ content
/// ```
#[derive(Debug, Clone, Copy)]
struct LinkTextParts<'a> {
    text: &'a str,
    start_offset: usize,
    end_offset: usize,
}

impl<'a> LinkTextParts<'a> {
    fn new(text: &'a str) -> LinkTextParts<'a> {
        LinkTextParts {
            text,
            start_offset: 0,
            end_offset: text.len(),
        }
    }

    fn prefix(&self) -> &'a str {
        &self.text[..self.start_offset]
    }

    fn suffix(&self) -> &'a str {
        &self.text[self.end_offset..]
    }

    fn content(&self) -> &'a str {
        &self.text[self.start_offset..self.end_offset]
    }

    fn sub_sequence(self, start: usize, end: usize) -> LinkTextParts<'a> {
        LinkTextParts {
            text: self.text,
            start_offset: self.start_offset + start,
            end_offset: self.start_offset + end,
        }
    }

    fn remove_prefix(self, length: usize) -> LinkTextParts<'a> {
        let content_length = self.content().len();
        self.sub_sequence(length, content_length)
    }

    fn remove_suffix(self, length: usize) -> LinkTextParts<'a> {
        let content_length = self.content().len();
        self.sub_sequence(0, content_length - length)
    }

    /// "[func]" -> "func"
    fn trim_brackets(self) -> LinkTextParts<'a> {
        let content = self.content();
        if content.len() >= 2 && content.starts_with('[') && content.ends_with(']') {
            self.sub_sequence(1, content.len() - 1)
        } else {
            self
        }
    }

    /// "`func`" -> "func". Removes any number of backticks at the beginning and the end.
    /// Rustdoc also removes backticks in the middle, but we don't support it.
    fn trim_backticks(self) -> Option<LinkTextParts<'a>> {
        self.trim_char(|c| c == '`')
    }

    fn trim_whitespaces(self) -> Option<LinkTextParts<'a>> {
        self.trim_char(char::is_whitespace)
    }

    fn trim_char(self, filter: impl Fn(char) -> bool) -> Option<LinkTextParts<'a>> {
        let content = self.content();
        let trimmed_start = content.trim_start_matches(&filter);
        if trimmed_start.is_empty() {
            return None;
        }
        let start = content.len() - trimmed_start.len();
        let end = start + trimmed_start.trim_end_matches(&filter).len();
        Some(self.sub_sequence(start, end))
    }

    /// "mod1::mod2#anchor" -> "mod1::mod2"
    fn remove_hash_anchor(self) -> Option<LinkTextParts<'a>> {
        let parts: Vec<&str> = self.content().split('#').collect();
        match parts.as_slice() {
            // No anchors.
            [_] => Some(self),
            // An anchor to an element of the current page is ignored.
            [link, _] if link.trim().is_empty() => None,
            [_, hash] => Some(self.remove_suffix("#".len() + hash.len())),
            // Multiple `#`s make an invalid link.
            _ => None,
        }
    }

    /// "fn@func" -> "func", "gen!()" -> "gen"
    fn remove_disambiguator(self) -> Option<LinkTextParts<'a>> {
        let content = self.content();
        if let Some(index) = content.find('@') {
            let prefix = &content[..index];
            if !KNOWN_PREFIXES.contains(&prefix) {
                return None;
            }
            let parts = self.remove_prefix(prefix.len() + "@".len());
            return (!parts.content().trim().is_empty()).then_some(parts);
        }
        for suffix in KNOWN_SUFFIXES {
            if content.ends_with(suffix) && content.len() > suffix.len() {
                return Some(self.remove_suffix(suffix.len()));
            }
        }
        Some(self)
    }
}

const KNOWN_PREFIXES: &[&str] = &[
    "struct",
    "enum",
    "trait",
    "union",
    "module",
    "mod",
    "const",
    "constant",
    "static",
    "function",
    "fn",
    "method",
    "derive",
    "type",
    "value",
    "macro",
    "prim",
    "primitive",
];

const KNOWN_SUFFIXES: &[&str] = &["!()", "!{}", "![]", "()", "!"];

/// Parses doc link destinations as Rust paths, mirroring `preprocess_link` in
/// `src/librustdoc/passes/collect_intra_doc_links.rs`:
/// - remove backticks
/// - remove the hash suffix
/// - remove the disambiguator prefix/suffix
/// - parse the path using the usual parser (it parses generics if any)
pub struct RsDocLinkDestinationParser;

impl RsDocLinkDestinationParser {
    pub fn parse(text: &str, path_parser: RsPathParser<'_>) -> Vec<GreenElement> {
        Self::do_parse(text, path_parser, false).unwrap_or_else(|| vec![doc_data_leaf(text)])
    }

    pub fn parse_short_link(
        text: &str,
        path_parser: RsPathParser<'_>,
    ) -> Option<Vec<GreenElement>> {
        Self::do_parse(text, path_parser, true)
    }

    fn do_parse(
        text: &str,
        path_parser: RsPathParser<'_>,
        is_short_link: bool,
    ) -> Option<Vec<GreenElement>> {
        let info = parse_link(text, is_short_link)?;
        let content = info.content();
        let path = path_parser(content)?;
        let path_len: usize = path
            .iter()
            .map(|element| element.text_len().raw() as usize)
            .sum();
        if path_len != content.len() {
            return None;
        }
        let mut elements = Vec::with_capacity(path.len() + 2);
        if !info.prefix().is_empty() {
            elements.push(doc_data_leaf(info.prefix()));
        }
        elements.extend(path);
        if !info.suffix().is_empty() {
            elements.push(doc_data_leaf(info.suffix()));
        }
        Some(elements)
    }
}

fn parse_link(text: &str, is_short_link: bool) -> Option<LinkTextParts<'_>> {
    if text.is_empty() || text.contains('/') {
        return None;
    }
    let parts = LinkTextParts::new(text);
    let parts = if is_short_link {
        parts.trim_brackets().trim_whitespaces()?
    } else {
        parts
    };
    parts
        .trim_backticks()?
        .remove_hash_anchor()?
        .remove_disambiguator()
        .filter(|parts| can_be_correct_link(parts.content()))
}

fn can_be_correct_link(link: &str) -> bool {
    link.chars()
        .all(|c| c.is_alphanumeric() || ":_<>, !*&;".contains(c))
}

fn doc_data_leaf(text: &str) -> GreenElement {
    GreenToken::new(DOC_DATA.raw(), text).into()
}
