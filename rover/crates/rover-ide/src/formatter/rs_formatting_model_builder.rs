//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/RsFormattingModelBuilder.kt

use rover_base::text::{TextRange, TextSize};
use rover_syntax::generated::SyntaxKind::*;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::{RS_RAW_LITERALS, RS_STRING_LITERALS, token_set_of};

use crate::framework::{Alignment, Block, Indent, Wrap};

use super::blocks::{
    RsFmtBlock, RsMacroArgFmtBlock, RsMultilineStringLiteralBlock, RsVerbatimFmtBlock,
};
use super::rs_fmt_context::RsFmtContext;
use super::util::{CodeStyleSettings, has_rustfmt_skip_attr};

const MACRO_COMPOSITE_NODES: TokenSet = token_set_of(&[
    MACRO_BODY,
    MACRO_CASE,
    MACRO_PATTERN,
    MACRO_PATTERN_CONTENTS,
    MACRO_BINDING,
    MACRO_BINDING_GROUP,
    MACRO_EXPANSION,
    MACRO_EXPANSION_CONTENTS,
    MACRO_REFERENCE,
    MACRO_EXPANSION_REFERENCE_GROUP,
    MACRO_BINDING_GROUP_SEPARATOR,
    META_VAR_IDENTIFIER,
    MACRO_ARGUMENT,
    MACRO_ARGUMENT_TT,
]);

/// A block that is backed by a syntax element, IntelliJ's `ASTBlock`.
pub trait ASTBlock: Block {
    fn node(&self) -> &SyntaxElement;
}

pub struct RsFormattingModelBuilder;

impl RsFormattingModelBuilder {
    pub fn get_range_affecting_indent(
        &self,
        _file: Option<&SyntaxNode>,
        _offset: TextSize,
        _element_at_offset: Option<&SyntaxElement>,
    ) -> Option<TextRange> {
        None
    }

    /// The root block of the formatting model of `element`. Pass it to
    /// [`format_file`](crate::framework::format_file) or
    /// [`format_ranges`](crate::framework::format_ranges) together with the text of the file
    /// and [`CodeStyleSettings::common_settings`].
    pub fn create_model(
        &self,
        element: &SyntaxNode,
        settings: &CodeStyleSettings,
    ) -> Box<dyn ASTBlock> {
        let ctx = RsFmtContext::create(settings);
        RsFormattingModelBuilder::create_block(
            SyntaxElement::Node(element.clone()),
            None,
            Some(Indent::none()),
            None,
            ctx,
        )
    }

    pub fn create_block(
        node: SyntaxElement,
        alignment: Option<Alignment>,
        indent: Option<Indent>,
        wrap: Option<Wrap>,
        ctx: RsFmtContext,
    ) -> Box<dyn ASTBlock> {
        let kind = node.kind();

        if node.as_node().is_some_and(has_rustfmt_skip_attr) {
            return Box::new(RsVerbatimFmtBlock::new(node, alignment, indent, wrap));
        }

        if MACRO_COMPOSITE_NODES.contains(kind) {
            return Box::new(RsMacroArgFmtBlock::new(node, alignment, indent, wrap, ctx));
        }

        if (RS_STRING_LITERALS.contains(kind) || RS_RAW_LITERALS.contains(kind))
            && node.text().contains('\n')
        {
            return Box::new(RsMultilineStringLiteralBlock::new(
                node, alignment, indent, wrap,
            ));
        }

        Box::new(RsFmtBlock::new(node, alignment, indent, wrap, ctx))
    }
}
