//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/blocks/RsMultilineStringLiteralBlock.kt

use std::fmt;

use rover_base::text::{TextRange, TextSize};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;

use crate::formatter::ASTBlock;
use crate::framework::formatting::{Alignment, Block, ChildAttributes, Indent, Spacing, Wrap};

/// Rust has multiline string literals, and whitespace inside them is actually significant.
///
/// By default, the formatter will add and remove indentation **inside** string literals
/// without a moment of hesitation. To handle this situation, we create a separate block
/// for each line of the string literal, and forbid messing with whitespace between them.
pub struct RsMultilineStringLiteralBlock {
    node: SyntaxElement,
    alignment: Option<Alignment>,
    indent: Option<Indent>,
    wrap: Option<Wrap>,
}

impl RsMultilineStringLiteralBlock {
    pub fn new(
        node: SyntaxElement,
        alignment: Option<Alignment>,
        indent: Option<Indent>,
        wrap: Option<Wrap>,
    ) -> RsMultilineStringLiteralBlock {
        RsMultilineStringLiteralBlock {
            node,
            alignment,
            indent,
            wrap,
        }
    }

    pub fn node(&self) -> &SyntaxElement {
        &self.node
    }
}

impl ASTBlock for RsMultilineStringLiteralBlock {
    fn node(&self) -> &SyntaxElement {
        &self.node
    }
}

impl Block for RsMultilineStringLiteralBlock {
    fn text_range(&self) -> TextRange {
        self.node.text_range()
    }

    fn node_kind(&self) -> Option<RawSyntaxKind> {
        Some(self.node.kind())
    }

    fn ast_node(&self) -> Option<SyntaxElement> {
        Some(self.node.clone())
    }

    fn sub_blocks(&self) -> Vec<Box<dyn Block>> {
        line_blocks(&self.node)
    }

    fn wrap(&self) -> Option<Wrap> {
        self.wrap.clone()
    }

    fn indent(&self) -> Option<Indent> {
        self.indent
    }

    fn alignment(&self) -> Option<Alignment> {
        self.alignment.clone()
    }

    fn spacing(&self, _child1: Option<&dyn Block>, _child2: &dyn Block) -> Option<Spacing> {
        Some(Spacing::read_only())
    }

    fn child_attributes(&self, _new_child_index: usize) -> ChildAttributes {
        ChildAttributes::new(None, None)
    }

    fn is_incomplete(&self) -> bool {
        false
    }

    fn is_leaf(&self) -> bool {
        false
    }
}

/// A block for each line of `node`. Every block but the first starts with the line break, so
/// there is no whitespace between the blocks for the formatter to change.
pub(super) fn line_blocks(node: &SyntaxElement) -> Vec<Box<dyn Block>> {
    let text = node.text();
    let line = |start: usize, end: usize| -> Box<dyn Block> {
        let range = TextRange::new(TextSize::of(&text[..start]), TextSize::of(&text[..end]));
        Box::new(RsLineBlock::new(node.clone(), range))
    };

    let mut result = Vec::new();
    let mut start_offset = 0;
    for (idx, c) in text.char_indices() {
        if c == '\n' {
            result.push(line(start_offset, idx));
            start_offset = idx;
        }
    }
    if start_offset < text.len() {
        result.push(line(start_offset, text.len()));
    }
    result
}

struct RsLineBlock {
    node: SyntaxElement,
    text_range: TextRange,
}

impl RsLineBlock {
    /// `range_in_parent` is relative to the start of `node`.
    fn new(node: SyntaxElement, range_in_parent: TextRange) -> RsLineBlock {
        let text_range = range_in_parent.shift_right(node.text_range().start());
        RsLineBlock { node, text_range }
    }
}

impl Block for RsLineBlock {
    fn text_range(&self) -> TextRange {
        self.text_range
    }

    fn node_kind(&self) -> Option<RawSyntaxKind> {
        Some(self.node.kind())
    }

    fn sub_blocks(&self) -> Vec<Box<dyn Block>> {
        Vec::new()
    }

    fn spacing(&self, _child1: Option<&dyn Block>, _child2: &dyn Block) -> Option<Spacing> {
        None
    }

    fn child_attributes(&self, _new_child_index: usize) -> ChildAttributes {
        ChildAttributes::new(None, None)
    }

    fn is_incomplete(&self) -> bool {
        false
    }

    fn is_leaf(&self) -> bool {
        true
    }
}

impl fmt::Debug for RsLineBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let range = self.text_range.relative_to(self.node.text_range());
        let text = self.node.text();
        let line = range.map_or("", |range| range.substring(&text));
        write!(f, "\"{}\"", line.replace('\n', "\\n").replace('"', "\\\""))
    }
}
