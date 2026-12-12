//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/mover/RsMatchArmUpDownMover.kt

use std::collections::BTreeSet;

use rover_core::psi::ext::PsiElementSyntaxElementExt;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::{RsMatchArm, SyntaxKind};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::text_edit::TextEdit;

use super::rs_line_mover::{
    MoveInfo, RangeEndpoint, RsLineMover, UpDownMoverTestMarks, is_moving_out_of_brace_block,
};
use super::rs_statement_up_down_mover::RsStatementUpDownMover;
use crate::framework::editor::Editor;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsMatchArmUpDownMover;

impl RsLineMover for RsMatchArmUpDownMover {
    fn find_movable_ancestor(
        &self,
        psi: &SyntaxElement,
        _endpoint: RangeEndpoint,
    ) -> Option<SyntaxElement> {
        if RsStatementUpDownMover::is_movable_element(psi) {
            return None;
        }
        let mut current = Some(psi.clone());
        while let Some(element) = current {
            if element.kind() == SyntaxKind::MATCH_ARM.raw() {
                return Some(element);
            }
            current = element.parent().map(SyntaxElement::from);
        }
        None
    }

    fn can_apply(
        &self,
        first_movable_element: &SyntaxElement,
        second_movable_element: &SyntaxElement,
    ) -> bool {
        let Some(first_match_body) = ancestor_match_body(first_movable_element) else {
            return false;
        };
        let Some(second_match_body) = ancestor_match_body(second_movable_element) else {
            return false;
        };
        // We shouldn't apply this mover for match arms from different match expressions
        first_match_body == second_match_body
    }

    fn find_target_element(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxElement> {
        if is_moving_out_of_brace_block(sibling, down) {
            UpDownMoverTestMarks::MOVE_OUT_OF_MATCH.hit();
            return None;
        }
        Some(sibling.clone())
    }

    fn before_move(&self, db: &RoverDb, editor: &mut Editor, info: &mut MoveInfo, _down: bool) {
        let elements = [
            info.to_move
                .as_ref()
                .and_then(|it| it.first_element.clone()),
            info.to_move.as_ref().and_then(|it| it.last_element.clone()),
            info.to_move2
                .as_ref()
                .and_then(|it| it.first_element.clone()),
        ];
        let comma_offsets: BTreeSet<_> = elements
            .into_iter()
            .flatten()
            .filter_map(|element| RsMatchArm::cast(element.into_node()?))
            .filter(needs_comma)
            .map(|arm| arm.syntax().text_range().end())
            .collect();
        if comma_offsets.is_empty() {
            return;
        }
        let mut edit = TextEdit::builder();
        for offset in comma_offsets {
            edit.insert(offset, ",");
        }
        let applied = edit
            .finish()
            .map_err(|error| error.to_string())
            .and_then(|edit| editor.apply_edit(&edit).map_err(|error| error.to_string()))
            .and_then(|()| {
                editor
                    .commit(db)
                    .map(drop)
                    .map_err(|error| error.to_string())
            });
        if let Err(error) = applied {
            tracing::error!("cannot add commas after match arms: {error}");
        }
    }
}

fn ancestor_match_body(element: &SyntaxElement) -> Option<SyntaxNode> {
    element
        .parent()?
        .ancestors()
        .find(|it| it.kind() == SyntaxKind::MATCH_BODY.raw())
}

fn needs_comma(arm: &RsMatchArm) -> bool {
    let Some(match_body) = arm
        .syntax()
        .parent()
        .filter(|it| it.kind() == SyntaxKind::MATCH_BODY.raw())
    else {
        return false;
    };
    let is_last_arm = match_body
        .last_child_or_token()
        .and_then(|it| it.get_prev_non_comment_sibling())
        .is_some_and(|it| it.as_node() == Some(arm.syntax()));
    is_last_arm
        && arm
            .syntax()
            .last_child_or_token()
            .is_some_and(|it| it.kind() != SyntaxKind::COMMA.raw())
        && arm
            .expr()
            .and_then(|expr| expr.syntax().last_child_or_token())
            .is_none_or(|it| it.kind() != SyntaxKind::BLOCK.raw())
}
