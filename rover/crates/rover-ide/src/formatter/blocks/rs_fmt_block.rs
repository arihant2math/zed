//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/blocks/RsFmtBlock.kt

use std::fmt;
use std::rc::Rc;
use std::sync::OnceLock;

use rover_base::text::TextRange;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind::{self, *};
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;

use crate::formatter::RsFmtContext;
use crate::formatter::blocks::{SharedBlock, SyntheticRsFmtBlock};
use crate::formatter::impl_::*;
use crate::formatter::{ASTBlock, RsFormattingModelBuilder};
use crate::framework::formatting::{Alignment, Block, ChildAttributes, Indent, Spacing, Wrap};

pub struct RsFmtBlock {
    node: SyntaxElement,
    alignment: Option<Alignment>,
    indent: Option<Indent>,
    wrap: Option<Wrap>,
    pub ctx: RsFmtContext,
    sub_blocks: OnceLock<Vec<Rc<dyn Block>>>,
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
        let node_kind = self.node.kind();
        let parent_node = self.node.as_node();
        let shared_alignment = if FN_DECLS.contains(node_kind) {
            Some(Alignment::create())
        } else if node_kind == VALUE_PARAMETER_LIST.raw() {
            self.ctx.shared_alignment.clone()
        } else if node_kind == DOT_EXPR.raw() {
            let parent_is_dot_expr = self
                .node
                .parent()
                .is_some_and(|parent| parent.kind() == DOT_EXPR.raw());
            if parent_is_dot_expr {
                self.ctx.shared_alignment.clone()
            } else {
                Some(Alignment::create())
            }
        } else {
            None
        };
        let mut met_lbrace = false;
        let alignment = self.get_alignment_strategy();
        let is_flat_block = self.node.is_flat_block();

        let children_nodes: Vec<SyntaxElement> = match parent_node {
            Some(node) => node
                .children_with_tokens()
                .filter(|child| !child.is_whitespace_or_empty())
                .collect(),
            None => Vec::new(),
        };

        let children: Vec<Rc<dyn Block>> = children_nodes
            .into_iter()
            .map(|child| {
                if is_flat_block && child.is_block_delim(Some(&self.node)) {
                    met_lbrace = true;
                }

                let mut child_ctx = self.ctx.clone();
                child_ctx.met_lbrace = met_lbrace;
                child_ctx.shared_alignment = shared_alignment.clone();

                let block = RsFormattingModelBuilder::create_block(
                    child.clone(),
                    alignment.get_alignment(&child, parent_node, &child_ctx),
                    self.compute_indent(&child, &child_ctx),
                    None,
                    child_ctx,
                );
                let block: Rc<dyn ASTBlock> = Rc::from(block);
                block as Rc<dyn Block>
            })
            .collect();

        // Create fake `.sth` block here, so child indentation will
        // be relative to it when it starts from new line.
        // In other words: foo().bar().baz() => foo().baz()[.baz()]
        // We are using dot as our representative.
        if node_kind == DOT_EXPR.raw()
            && let Some(dot_index) = children
                .iter()
                .position(|block| block.node_kind() == Some(DOT.raw()))
        {
            let synthetic = SyntheticRsFmtBlock::new(
                Some(children[dot_index].clone()),
                children[dot_index..].to_vec(),
                None,
                None,
                None,
                self.ctx.clone(),
            );
            let mut blocks = children[..dot_index].to_vec();
            blocks.push(Rc::new(synthetic));
            return blocks;
        }

        children
    }
}

pub(crate) fn is_incomplete_node(element: &SyntaxElement) -> bool {
    let Some(node) = element.as_node() else {
        return false;
    };
    let last_child = std::iter::successors(node.last_child_or_token(), |child| {
        child.prev_sibling_or_token()
    })
    .find(|child| child.kind() != WHITE_SPACE.raw());
    match last_child {
        None => false,
        Some(child) => child.kind() == ERROR.raw() || is_incomplete_node(&child),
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

    fn spacing(&self, child1: Option<&dyn Block>, child2: &dyn Block) -> Option<Spacing> {
        self.compute_spacing(child1, child2, &self.ctx)
    }

    fn child_attributes(&self, new_child_index: usize) -> ChildAttributes {
        let kind = self.node.kind();
        if let Some(kind) = SyntaxKind::from_raw(kind)
            && CommaList::for_element(kind).is_some()
            && new_child_index > 1
        {
            let is_before_closing_brace = new_child_index + 1 == self.cached_sub_blocks().len();
            return if is_before_closing_brace {
                ChildAttributes::delegate_to_prev_child()
            } else {
                ChildAttributes::delegate_to_next_child()
            };
        }

        let indent = if self.node.is_flat_brace_block() {
            // Flat brace blocks do not have separate PSI node for content blocks
            // so we have to manually decide whether new child is before (no indent)
            // or after (normal indent) left brace node.
            let lbrace_index = self
                .cached_sub_blocks()
                .iter()
                .position(|block| block.node_kind() == Some(LBRACE.raw()));
            match lbrace_index {
                Some(index) if index < new_child_index => Some(Indent::normal()),
                _ => Some(Indent::none()),
            }
        } else if self.node.is_delimited_block() {
            // We are inside some kind of {...}, [...], (...) or <...> block
            Some(Indent::normal())
        } else if RsExpr::can_cast(kind) {
            // Indent expressions (chain calls, binary expressions, ...)
            Some(Indent::continuation_without_first())
        } else {
            Some(Indent::none())
        };
        ChildAttributes::new(indent, None)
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

impl fmt::Debug for RsFmtBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {:?}", self.node.text(), self.text_range())
    }
}
