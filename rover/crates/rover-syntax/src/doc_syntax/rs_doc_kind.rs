//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/doc/psi/RsDocKind.kt

use crate::doc_syntax::RsDocLine;
use crate::generated::SyntaxKind::{
    self, INNER_BLOCK_DOC_COMMENT, INNER_EOL_DOC_COMMENT, OUTER_BLOCK_DOC_COMMENT,
    OUTER_EOL_DOC_COMMENT,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RsDocKind {
    Attr,
    InnerBlock,
    OuterBlock,
    InnerEol,
    OuterEol,
}

fn is_blank(text: &str) -> bool {
    text.chars().all(char::is_whitespace)
}

impl RsDocKind {
    pub fn prefix(self) -> &'static str {
        match self {
            RsDocKind::Attr => "",
            RsDocKind::InnerBlock => "/*!",
            RsDocKind::OuterBlock => "/**",
            RsDocKind::InnerEol => "//!",
            RsDocKind::OuterEol => "///",
        }
    }

    pub fn infix(self) -> &'static str {
        match self {
            RsDocKind::Attr => "",
            RsDocKind::InnerBlock | RsDocKind::OuterBlock => "*",
            RsDocKind::InnerEol => "//!",
            RsDocKind::OuterEol => "///",
        }
    }

    pub fn suffix(self) -> &'static str {
        if self.is_block() { "*/" } else { "" }
    }

    pub fn is_block(self) -> bool {
        matches!(self, RsDocKind::InnerBlock | RsDocKind::OuterBlock)
    }

    /// The doc kind of a doc comment token type, `None` if `token_type` is not one of
    /// `RS_DOC_COMMENTS`.
    pub fn of(token_type: SyntaxKind) -> Option<RsDocKind> {
        match token_type {
            INNER_BLOCK_DOC_COMMENT => Some(RsDocKind::InnerBlock),
            OUTER_BLOCK_DOC_COMMENT => Some(RsDocKind::OuterBlock),
            INNER_EOL_DOC_COMMENT => Some(RsDocKind::InnerEol),
            OUTER_EOL_DOC_COMMENT => Some(RsDocKind::OuterEol),
            _ => None,
        }
    }

    /// Removes doc comment decoration from the lines of a doc comment token.
    ///
    /// Expects the text of a valid doc comment token and performs no validation.
    fn remove_decoration_from(self, lines: Vec<RsDocLine<'_>>) -> Vec<RsDocLine<'_>> {
        match self {
            RsDocKind::Attr => remove_attr_decoration(lines),
            RsDocKind::InnerBlock | RsDocKind::OuterBlock => self.remove_block_decoration(lines),
            RsDocKind::InnerEol | RsDocKind::OuterEol => self.remove_eol_decoration(lines),
        }
    }

    pub fn remove_decoration_to_lines(self, text: &str) -> Vec<RsDocLine<'_>> {
        self.remove_decoration_from(RsDocLine::split_lines(text).collect())
    }

    pub fn remove_decoration(self, text: &str) -> Vec<&str> {
        self.remove_decoration_to_lines(text)
            .into_iter()
            .filter(|line| !line.is_removed)
            .map(|line| line.content())
            .collect()
    }

    fn remove_eol_decoration(self, lines: Vec<RsDocLine<'_>>) -> Vec<RsDocLine<'_>> {
        let infix = self.infix();
        remove_common_indent(
            lines
                .into_iter()
                .map(|line| line.trim_start().remove_prefix(infix))
                .collect(),
        )
    }

    fn remove_block_decoration(self, mut lines: Vec<RsDocLine<'_>>) -> Vec<RsDocLine<'_>> {
        if lines.is_empty() {
            return lines;
        }
        lines[0] = lines[0].remove_prefix(self.prefix());
        let last = lines.len() - 1;
        lines[last] = lines[last].remove_suffix(self.suffix());
        remove_attr_decoration(lines)
    }
}

/// See `unindent_comments.rs` in librustdoc.
fn remove_common_indent(lines: Vec<RsDocLine<'_>>) -> Vec<RsDocLine<'_>> {
    let min_indent = lines
        .iter()
        .filter(|line| !line.is_removed && !is_blank(line.content()))
        .map(RsDocLine::count_start_whitespace)
        .min()
        .unwrap_or(usize::MAX);
    lines
        .into_iter()
        .map(|line| {
            let length = line.content_length();
            line.substring(min_indent.min(length))
        })
        .collect()
}

/// See `rustc_ast::util::comments::beautify_doc_string`.
fn remove_attr_decoration(lines: Vec<RsDocLine<'_>>) -> Vec<RsDocLine<'_>> {
    if lines.len() <= 1 {
        return lines;
    }
    let lines = do_vertical_trim(lines);
    let indent = calculate_common_indent_before_asterisk(&lines);
    let lines = match indent {
        Some(indent) => lines
            .into_iter()
            .map(|line| {
                let length = line.content_length();
                line.substring(indent.saturating_add(1).min(length))
            })
            .collect(),
        None => lines,
    };
    remove_common_indent(lines)
}

/// Removes whitespace-only lines from the start and the end.
fn do_vertical_trim(mut lines: Vec<RsDocLine<'_>>) -> Vec<RsDocLine<'_>> {
    let mut start = 0;
    let mut end = lines.len();

    // The first line of all stars is omitted.
    if lines[0].content().chars().all(|c| c == '*') {
        start += 1;
    }
    while start < end && is_blank(lines[start].content()) {
        start += 1;
    }
    // Like the first, a last line of all stars is omitted. Its first char is skipped as rustc
    // does.
    if end > start && {
        let content = lines[end - 1].content();
        content.is_empty() || content.chars().skip(1).all(|c| c == '*')
    } {
        end -= 1;
    }
    while end > start && is_blank(lines[end - 1].content()) {
        end -= 1;
    }

    for line in &mut lines[..start] {
        *line = line.mark_removed();
    }
    for line in &mut lines[end..] {
        *line = line.mark_removed();
    }
    lines
}

/// The common indent before `*`, if possible.
fn calculate_common_indent_before_asterisk(lines: &[RsDocLine<'_>]) -> Option<usize> {
    let mut indent = usize::MAX;
    let mut first = true;
    for line in lines {
        if line.is_removed {
            continue;
        }
        for (j, c) in line.content().chars().enumerate() {
            if j > indent || !"* \t".contains(c) {
                return None;
            }
            if c == '*' {
                if first {
                    indent = j;
                    first = false;
                } else if indent != j {
                    return None;
                }
                break;
            }
        }
        if indent >= line.content_length() {
            return None;
        }
    }
    Some(indent)
}
