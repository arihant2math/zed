//! The block of a node the formatter must leave as written.

use std::fmt;

use rover_base::text::TextRange;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;

use crate::formatter::ASTBlock;
use crate::framework::formatting::{Alignment, Block, ChildAttributes, Indent, Spacing, Wrap};

use super::rs_multiline_string_literal_block::line_blocks;

/// A node formatted as written, such as an item marked with `#[rustfmt::skip]`: only the
/// whitespace before it follows the code style, the whitespace inside it is kept.
pub struct RsVerbatimFmtBlock {
    node: SyntaxElement,
    alignment: Option<Alignment>,
    indent: Option<Indent>,
    wrap: Option<Wrap>,
}

impl RsVerbatimFmtBlock {
    pub fn new(
        node: SyntaxElement,
        alignment: Option<Alignment>,
        indent: Option<Indent>,
        wrap: Option<Wrap>,
    ) -> RsVerbatimFmtBlock {
        RsVerbatimFmtBlock {
            node,
            alignment,
            indent,
            wrap,
        }
    }
}

impl ASTBlock for RsVerbatimFmtBlock {
    fn node(&self) -> &SyntaxElement {
        &self.node
    }
}

impl Block for RsVerbatimFmtBlock {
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

impl fmt::Debug for RsVerbatimFmtBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "verbatim {:?}", self.text_range())
    }
}
