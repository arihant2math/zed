//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/blocks/SyntheticRsFmtBlock.kt

use std::fmt;
use std::sync::Arc;

use rover_base::text::TextRange;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;

use crate::formatter::RsFmtContext;
use crate::formatter::impl_::*;
use crate::framework::formatting::{Alignment, Block, ChildAttributes, Indent, Spacing, Wrap};

/// A block shared between a synthetic block and its parent.
pub(crate) struct SharedBlock(pub(crate) Arc<dyn Block>);

impl Block for SharedBlock {
    fn text_range(&self) -> TextRange {
        self.0.text_range()
    }

    fn node_kind(&self) -> Option<RawSyntaxKind> {
        self.0.node_kind()
    }

    fn ast_node(&self) -> Option<SyntaxElement> {
        self.0.ast_node()
    }

    fn sub_blocks(&self) -> Vec<Box<dyn Block>> {
        self.0.sub_blocks()
    }

    fn wrap(&self) -> Option<Wrap> {
        self.0.wrap()
    }

    fn indent(&self) -> Option<Indent> {
        self.0.indent()
    }

    fn alignment(&self) -> Option<Alignment> {
        self.0.alignment()
    }

    fn spacing(&self, child1: Option<&dyn Block>, child2: &dyn Block) -> Option<Spacing> {
        self.0.spacing(child1, child2)
    }

    fn child_attributes(&self, new_child_index: usize) -> ChildAttributes {
        self.0.child_attributes(new_child_index)
    }

    fn is_incomplete(&self) -> bool {
        self.0.is_incomplete()
    }

    fn is_leaf(&self) -> bool {
        self.0.is_leaf()
    }
}

/// Synthetic formatting block wraps a subsequence of sub blocks
/// and presents itself as one of the members of this subsequence.
pub struct SyntheticRsFmtBlock {
    pub representative: Option<Arc<dyn Block>>,
    sub_blocks: Vec<Arc<dyn Block>>,
    alignment: Option<Alignment>,
    indent: Option<Indent>,
    wrap: Option<Wrap>,
    pub ctx: RsFmtContext,
    text_range: TextRange,
}

impl SyntheticRsFmtBlock {
    /// Panics if `sub_blocks` is empty.
    pub fn new(
        representative: Option<Arc<dyn Block>>,
        sub_blocks: Vec<Arc<dyn Block>>,
        alignment: Option<Alignment>,
        indent: Option<Indent>,
        wrap: Option<Wrap>,
        ctx: RsFmtContext,
    ) -> SyntheticRsFmtBlock {
        let (Some(first), Some(last)) = (sub_blocks.first(), sub_blocks.last()) else {
            panic!("tried to build empty synthetic block");
        };
        let text_range = TextRange::new(first.text_range().start(), last.text_range().end());
        SyntheticRsFmtBlock {
            representative,
            sub_blocks,
            alignment,
            indent,
            wrap,
            ctx,
            text_range,
        }
    }
}

impl Block for SyntheticRsFmtBlock {
    fn text_range(&self) -> TextRange {
        self.text_range
    }

    fn node_kind(&self) -> Option<RawSyntaxKind> {
        self.representative.as_ref()?.node_kind()
    }

    fn ast_node(&self) -> Option<SyntaxElement> {
        self.representative.as_ref()?.ast_node()
    }

    fn sub_blocks(&self) -> Vec<Box<dyn Block>> {
        self.sub_blocks
            .iter()
            .map(|block| Box::new(SharedBlock(block.clone())) as Box<dyn Block>)
            .collect()
    }

    fn wrap(&self) -> Option<Wrap> {
        self.wrap
            .clone()
            .or_else(|| self.representative.as_ref()?.wrap())
    }

    fn indent(&self) -> Option<Indent> {
        self.indent
            .or_else(|| self.representative.as_ref()?.indent())
    }

    fn alignment(&self) -> Option<Alignment> {
        self.alignment
            .clone()
            .or_else(|| self.representative.as_ref()?.alignment())
    }

    fn spacing(&self, child1: Option<&dyn Block>, child2: &dyn Block) -> Option<Spacing> {
        self.compute_spacing(child1, child2, &self.ctx)
    }

    fn child_attributes(&self, _new_child_index: usize) -> ChildAttributes {
        ChildAttributes::new(self.indent, None)
    }

    fn is_incomplete(&self) -> bool {
        self.sub_blocks
            .last()
            .is_some_and(|block| block.is_incomplete())
    }

    fn is_leaf(&self) -> bool {
        false
    }
}

impl fmt::Debug for SyntheticRsFmtBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<rust synthetic> {:?}", self.text_range)
    }
}
