//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/blocks/RsMacroArgFmtBlock.kt

use std::rc::Rc;
use std::sync::OnceLock;

use rover_base::text::TextRange;
use rover_syntax::generated::syntax_kind::SyntaxKind::{self, *};
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::literal::MacroBraces;
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_set::TokenSet;

use crate::formatter::RsFmtContext;
use crate::formatter::blocks::{SharedBlock, is_incomplete_node};
use crate::formatter::impl_::UtilsAstNodeExt;
use crate::formatter::{ASTBlock, RsFormattingModelBuilder};
use crate::framework::formatting::{Alignment, Block, ChildAttributes, Indent, Spacing, Wrap};

const SUBTREES: TokenSet = TokenSet::new(&[
    MACRO_ARGUMENT.raw(),
    MACRO_ARGUMENT_TT.raw(),
    MACRO_BODY.raw(),
    MACRO_PATTERN.raw(),
    MACRO_EXPANSION.raw(),
]);

pub struct RsMacroArgFmtBlock {
    node: SyntaxElement,
    alignment: Option<Alignment>,
    indent: Option<Indent>,
    wrap: Option<Wrap>,
    pub ctx: RsFmtContext,
    sub_blocks: OnceLock<Vec<Rc<dyn Block>>>,
    is_incomplete: OnceLock<bool>,
}

impl RsMacroArgFmtBlock {
    pub fn new(
        node: SyntaxElement,
        alignment: Option<Alignment>,
        indent: Option<Indent>,
        wrap: Option<Wrap>,
        ctx: RsFmtContext,
    ) -> RsMacroArgFmtBlock {
        RsMacroArgFmtBlock {
            node,
            alignment,
            indent,
            wrap,
            ctx,
            sub_blocks: OnceLock::new(),
            is_incomplete: OnceLock::new(),
        }
    }

    pub fn node(&self) -> &SyntaxElement {
        &self.node
    }

    fn cached_sub_blocks(&self) -> &[Rc<dyn Block>] {
        self.sub_blocks.get_or_init(|| self.build_children())
    }

    fn build_children(&self) -> Vec<Rc<dyn Block>> {
        let Some(node) = self.node.as_node() else {
            return Vec::new();
        };
        node.children_with_tokens()
            .filter(|child| !child.is_whitespace_or_empty())
            .map(|child| {
                let indent = self.compute_indent_for_child(&child);
                let block: Rc<dyn ASTBlock> = Rc::from(RsFormattingModelBuilder::create_block(
                    child,
                    None,
                    indent,
                    None,
                    self.ctx.clone(),
                ));
                block as Rc<dyn Block>
            })
            .collect()
    }

    fn compute_indent_for_child(&self, child: &SyntaxElement) -> Option<Indent> {
        if !SUBTREES.contains(self.node.kind()) {
            return Some(Indent::none());
        }
        let is_brace = SyntaxKind::from_raw(child.kind())
            .and_then(MacroBraces::from_token)
            .is_some();
        Some(if is_brace {
            Indent::none()
        } else {
            Indent::normal()
        })
    }
}

impl ASTBlock for RsMacroArgFmtBlock {
    fn node(&self) -> &SyntaxElement {
        &self.node
    }
}

impl Block for RsMacroArgFmtBlock {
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
        self.cached_sub_blocks()
            .iter()
            .map(|block| Box::new(SharedBlock(block.clone())) as Box<dyn Block>)
            .collect()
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
        let indent = if SUBTREES.contains(self.node.kind()) {
            Indent::normal()
        } else {
            Indent::none()
        };
        ChildAttributes::new(Some(indent), None)
    }

    fn is_incomplete(&self) -> bool {
        *self
            .is_incomplete
            .get_or_init(|| is_incomplete_node(&self.node))
    }

    fn is_leaf(&self) -> bool {
        match &self.node {
            SyntaxElement::Node(node) => node.first_child_or_token().is_none(),
            SyntaxElement::Token(_) => true,
        }
    }
}
