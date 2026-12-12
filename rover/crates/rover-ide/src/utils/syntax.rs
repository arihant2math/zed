//! Whitespace and indentation of syntax elements.

use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};

/// Whether `element` is a whitespace token.
pub(crate) fn is_whitespace(element: &SyntaxElement) -> bool {
    element.kind() == SyntaxKind::WHITE_SPACE.raw()
}

/// The indentation of `element` if it is the first thing on its line, i.e. the text after the
/// last line break of the whitespace before it.
pub(crate) fn leading_line_indent(element: &SyntaxElement) -> Option<String> {
    match element.prev_sibling_or_token()? {
        SyntaxElement::Token(token) if token.kind() == SyntaxKind::WHITE_SPACE.raw() => token
            .text()
            .rsplit_once('\n')
            .map(|(_, indent)| indent.to_owned()),
        _ => None,
    }
}

/// The indentation of the line `node` starts on, empty if it isn't the first thing on the line.
pub(crate) fn line_indent(node: &SyntaxNode) -> String {
    leading_line_indent(&SyntaxElement::Node(node.clone())).unwrap_or_default()
}
