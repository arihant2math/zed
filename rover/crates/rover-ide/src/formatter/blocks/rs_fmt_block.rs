//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/blocks/RsFmtBlock.kt

use std::fmt;
use std::sync::OnceLock;

use rover_base::text::TextRange;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;

use crate::formatter::ASTBlock;
use crate::formatter::RsFmtContext;
use crate::formatter::impl_::*;
use crate::framework::formatting::{Alignment, Block, ChildAttributes, Indent, Spacing, Wrap};

pub struct RsFmtBlock {
    node: SyntaxElement,
    alignment: Option<Alignment>,
    indent: Option<Indent>,
    wrap: Option<Wrap>,
    pub ctx: RsFmtContext,
    is_incomplete: OnceLock<bool>,
}

impl RsFmtBlock {
    pub fn new(
        node: SyntaxElement,
        alignment: Option<Alignment>,
        indent: Option<Indent>,
        wrap: Option<Wrap>,
        ctx: RsFmtContext,
    ) -> RsFmtBlock {
        RsFmtBlock {
            node,
            alignment,
            indent,
            wrap,
            ctx,
            is_incomplete: OnceLock::new(),
        }
    }

    pub fn node(&self) -> &SyntaxElement {
        &self.node
    }

    fn build_children(&self) -> Vec<Box<dyn Block>> {
        todo!()
    }
}

impl ASTBlock for RsFmtBlock {
    fn node(&self) -> &SyntaxElement {
        &self.node
    }
}

impl Block for RsFmtBlock {
    fn text_range(&self) -> TextRange {
        self.node.text_range()
    }

    fn node_kind(&self) -> Option<RawSyntaxKind> {
        Some(self.node.kind())
    }

    fn sub_blocks(&self) -> Vec<Box<dyn Block>> {
        self.build_children()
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

    fn spacing(&self, child1: Option<&dyn Block>, child2: &dyn Block) -> Option<Spacing> {
        self.compute_spacing(child1, child2, &self.ctx)
    }

    fn child_attributes(&self, _new_child_index: usize) -> ChildAttributes {
        todo!()
    }

    fn is_incomplete(&self) -> bool {
        *self.is_incomplete.get_or_init(|| todo!())
    }

    fn is_leaf(&self) -> bool {
        match &self.node {
            SyntaxElement::Node(node) => node.first_child_or_token().is_none(),
            SyntaxElement::Token(_) => true,
        }
    }
}

impl fmt::Debug for RsFmtBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:?}", self.node.text(), self.text_range())
    }
}
