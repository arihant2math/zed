//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/formatter/impl/spacing.kt

use rover_syntax::generated::SyntaxKind;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::token_set::TokenSet;

use crate::formatter::settings::RsCodeStyleSettings;
use crate::formatter::RsFmtContext;
use crate::framework::formatting::{Block, CommonCodeStyleSettings, Spacing, SpacingBuilder};

pub fn create_spacing_builder(
    common_settings: &CommonCodeStyleSettings,
    rust_settings: &RsCodeStyleSettings,
) -> SpacingBuilder {
    todo!()
}

/// The spacing between the children of formatting blocks.
pub trait SpacingExt {
    fn compute_spacing(
        &self,
        child1: Option<&dyn Block>,
        child2: &dyn Block,
        ctx: &RsFmtContext,
    ) -> Option<Spacing>;
}

impl<B: Block> SpacingExt for B {
    fn compute_spacing(
        &self,
        child1: Option<&dyn Block>,
        child2: &dyn Block,
        ctx: &RsFmtContext,
    ) -> Option<Spacing> {
        todo!()
    }
}

struct SpacingContext<'a> {
    node1: SyntaxElement,
    node2: SyntaxElement,
    element_type1: SyntaxKind,
    element_type2: SyntaxKind,
    parent_type: Option<SyntaxKind>,
    parent_psi: Option<SyntaxNode>,
    nc_psi1: SyntaxElement,
    nc_psi2: SyntaxElement,
    ctx: &'a RsFmtContext,
}

impl<'a> SpacingContext<'a> {
    fn create(
        child1: &dyn Block,
        child2: &dyn Block,
        ctx: &'a RsFmtContext,
    ) -> Option<SpacingContext<'a>> {
        todo!()
    }

    /// Handles blocks of comments to get proper spacing between items and statements.
    fn omit_comment_blocks(
        node1: &SyntaxElement,
        node2: &SyntaxElement,
    ) -> (SyntaxElement, SyntaxElement) {
        todo!()
    }

    fn needs_blank_line_between_items(&self) -> bool {
        todo!()
    }
}

fn apply_for_each(
    builder: SpacingBuilder,
    token_set: TokenSet,
    block: impl FnMut(SpacingBuilder, RawSyntaxKind) -> SpacingBuilder,
) -> SpacingBuilder {
    token_set.iter().fold(builder, block)
}

fn line_break(min_line_feeds: i32, keep_line_breaks: bool, keep_blank_lines: i32) -> Spacing {
    Spacing::create_spacing(
        0,
        i32::MAX,
        min_line_feeds,
        keep_line_breaks,
        keep_blank_lines,
    )
}

fn has_line_break_after_in_same_parent(node: &SyntaxElement) -> bool {
    todo!()
}

fn has_line_break_before_in_same_parent(node: &SyntaxElement) -> bool {
    todo!()
}

fn is_white_space_with_line_break(element: Option<&SyntaxElement>) -> bool {
    todo!()
}
