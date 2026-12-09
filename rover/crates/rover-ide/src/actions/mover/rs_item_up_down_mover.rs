//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/mover/RsItemUpDownMover.kt

use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::SyntaxElement;
use rover_syntax::token_set::TokenSet;
use rover_syntax::token_type::token_set_of;

use super::rs_line_mover::{
    RangeEndpoint, RsLineMover, UpDownMoverTestMarks, is_moving_out_of_brace_block,
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsItemUpDownMover;

impl RsItemUpDownMover {
    const MOVABLE_ITEMS: TokenSet = token_set_of(&[
        SyntaxKind::TRAIT_ITEM,
        SyntaxKind::IMPL_ITEM,
        SyntaxKind::MACRO_CALL,
        SyntaxKind::MACRO,
        SyntaxKind::STRUCT_ITEM,
        SyntaxKind::ENUM_ITEM,
        SyntaxKind::MOD_ITEM,
        SyntaxKind::USE_ITEM,
        SyntaxKind::FUNCTION,
        SyntaxKind::CONSTANT,
        SyntaxKind::TYPE_ALIAS,
    ]);
}

impl RsLineMover for RsItemUpDownMover {
    fn find_movable_ancestor(
        &self,
        psi: &SyntaxElement,
        _endpoint: RangeEndpoint,
    ) -> Option<SyntaxElement> {
        let mut current = Some(psi.clone());
        while let Some(element) = current {
            if Self::MOVABLE_ITEMS.contains(element.kind()) {
                return Some(element);
            }
            current = element.parent().map(SyntaxElement::from);
        }
        None
    }

    fn find_target_element(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxElement> {
        if is_moving_out_of_brace_block(sibling, down)
            && sibling
                .parent()
                .is_some_and(|it| it.kind() == SyntaxKind::MEMBERS.raw())
        {
            UpDownMoverTestMarks::MOVE_OUT_OF_IMPL.hit();
            return None;
        }
        Some(sibling.clone())
    }
}
