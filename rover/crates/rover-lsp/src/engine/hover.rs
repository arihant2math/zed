//! Hover documentation: the quick documentation of the element at the cursor, rendered as
//! Markdown, and links to its external documentation.

use rover_core::psi::element::PsiElement;
use rover_db::RoverDb;
use rover_ide::docs::RsDocumentationProvider;
use rover_ide::framework::FilePosition;
use rover_syntax::red::SyntaxElement;

use crate::engine::analysis::{reference_at, reference_range, target_elements, token_at_position};
use crate::handlers::HoverResult;
use crate::protocol::ExternalDocsUrls;

pub fn hover(db: &RoverDb, position: FilePosition) -> Option<HoverResult> {
    let token = token_at_position(db, position)?;
    let element = target_elements(db, position).into_iter().next()?;
    let syntax = SyntaxElement::Node(element.psi().try_syntax(db)?);
    let html = RsDocumentationProvider.generate_doc(db, &syntax, Some(&token.clone().into()))?;
    let range = reference_at(db, &token)
        .and_then(|reference| reference_range(db, reference.as_ref()))
        .filter(|range| token.text_range().intersect(*range).is_some())
        .unwrap_or_else(|| token.text_range());
    Some(HoverResult {
        range: Some(range),
        markdown: html_to_markdown(&html),
    })
}

pub fn external_docs(db: &RoverDb, position: FilePosition) -> Option<ExternalDocsUrls> {
    let element = target_elements(db, position).into_iter().next()?;
    let syntax = SyntaxElement::Node(element.psi().try_syntax(db)?);
    let web = RsDocumentationProvider
        .get_url_for(db, &syntax, None)
        .into_iter()
        .next()?;
    Some(ExternalDocsUrls {
        web: Some(web),
        local: None,
    })
}

/// Renders the HTML of the documentation provider as Markdown: definitions become Rust code
/// blocks, the usual inline and block tags their Markdown counterparts, and other tags are
/// dropped.
pub fn html_to_markdown(html: &str) -> String {
    let mut out = MarkdownWriter::default();
    let mut rest = html;
    while !rest.is_empty() {
        match rest.find('<') {
            Some(0) => {
                let Some(end) = rest.find('>') else {
                    out.text(rest);
                    break;
                };
                out.tag(&rest[1..end]);
                rest = &rest[end + 1..];
            }
            Some(start) => {
                out.text(&rest[..start]);
                rest = &rest[start..];
            }
            None => {
                out.text(rest);
                break;
            }
        }
    }
    out.finish()
}

/// The text of an HTML message: tags dropped, line breaks kept, entities decoded.
pub fn html_to_text(html: &str) -> String {
    let mut text = String::new();
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        let Some(end) = rest[start..].find('>') else {
            break;
        };
        let tag = rest[start + 1..start + end].trim_start_matches('/');
        if tag.eq_ignore_ascii_case("br")
            || tag.eq_ignore_ascii_case("br/")
            || tag.eq_ignore_ascii_case("p")
        {
            text.push('\n');
        }
        rest = &rest[start + end + 1..];
    }
    text.push_str(rest);
    decode_entities(&text)
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join("\n")
}

#[derive(Default)]
struct MarkdownWriter {
    out: String,
    pre_depth: usize,
    links: Vec<Option<String>>,
    lists: Vec<Option<u32>>,
}

impl MarkdownWriter {
    fn text(&mut self, text: &str) {
        let text = decode_entities(text);
        if self.pre_depth > 0 {
            self.out.push_str(&text);
        } else {
            let mut last_space = self.out.ends_with([' ', '\n']) || self.out.is_empty();
            for c in text.chars() {
                if c.is_whitespace() {
                    if !last_space {
                        self.out.push(' ');
                        last_space = true;
                    }
                } else {
                    self.out.push(c);
                    last_space = false;
                }
            }
        }
    }

    fn tag(&mut self, tag: &str) {
        let closing = tag.starts_with('/');
        let tag = tag.trim_start_matches('/').trim_end_matches('/');
        let name_end = tag.find(char::is_whitespace).unwrap_or(tag.len());
        let name = tag[..name_end].to_ascii_lowercase();
        let attributes = &tag[name_end..];
        if self.pre_depth > 0 && name != "pre" {
            if name == "br" {
                self.out.push('\n');
            }
            return;
        }
        match (name.as_str(), closing) {
            ("pre", false) => {
                self.block_break();
                self.out.push_str("```rust\n");
                self.pre_depth += 1;
            }
            ("pre", true) => {
                self.pre_depth = self.pre_depth.saturating_sub(1);
                if !self.out.ends_with('\n') {
                    self.out.push('\n');
                }
                self.out.push_str("```\n\n");
            }
            ("p" | "div" | "table", _) | ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", true) => {
                self.block_break()
            }
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                self.block_break();
                let level = name[1..].parse::<usize>().unwrap_or(1);
                self.out.push_str(&"#".repeat(level));
                self.out.push(' ');
            }
            ("br" | "tr", _) => self.line_break(),
            ("hr", _) => {
                self.block_break();
                self.out.push_str("---\n\n");
            }
            ("b" | "strong", _) => self.out.push_str("**"),
            ("i" | "em", _) => self.out.push('_'),
            ("code", _) => self.out.push('`'),
            ("ul", false) => {
                self.block_break();
                self.lists.push(None);
            }
            ("ol", false) => {
                self.block_break();
                self.lists.push(Some(1));
            }
            ("ul" | "ol", true) => {
                self.lists.pop();
                self.block_break();
            }
            ("li", false) => {
                self.line_break();
                let depth = self.lists.len().saturating_sub(1);
                self.out.push_str(&"  ".repeat(depth));
                match self.lists.last_mut() {
                    Some(Some(number)) => {
                        self.out.push_str(&format!("{number}. "));
                        *number += 1;
                    }
                    _ => self.out.push_str("- "),
                }
            }
            ("a", false) => {
                let href = attribute(attributes, "href")
                    .filter(|href| href.starts_with("http://") || href.starts_with("https://"));
                if href.is_some() {
                    self.out.push('[');
                }
                self.links.push(href);
            }
            ("a", true) => {
                if let Some(Some(href)) = self.links.pop() {
                    self.out.push_str(&format!("]({href})"));
                }
            }
            _ => {}
        }
    }

    fn line_break(&mut self) {
        while self.out.ends_with(' ') {
            self.out.pop();
        }
        if !self.out.is_empty() && !self.out.ends_with('\n') {
            self.out.push('\n');
        }
    }

    fn block_break(&mut self) {
        self.line_break();
        if !self.out.is_empty() && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }

    fn finish(self) -> String {
        self.out.trim().to_owned()
    }
}

fn attribute(attributes: &str, name: &str) -> Option<String> {
    let start = attributes.find(&format!("{name}="))? + name.len() + 1;
    let rest = &attributes[start..];
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let end = rest[1..].find(quote)?;
        Some(decode_entities(&rest[1..=end]))
    } else {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        Some(decode_entities(&rest[..end]))
    }
}

fn decode_entities(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let Some(end) = rest.find(';').filter(|end| *end <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let entity = &rest[1..end];
        let decoded = match entity {
            "lt" => Some('<'),
            "gt" => Some('>'),
            "amp" => Some('&'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ => entity
                .strip_prefix("#x")
                .and_then(|hex| u32::from_str_radix(hex, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|dec| dec.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}
