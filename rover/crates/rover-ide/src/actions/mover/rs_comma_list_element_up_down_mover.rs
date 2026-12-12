//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/mover/RsCommaListElementUpDownMover.kt

use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::syntax_editor::SyntaxEditor;

use super::rs_line_mover::{
    MoveInfo, RangeEndpoint, RsLineMover, UpDownMoverTestMarks, first_non_white_element,
    is_moving_out_of_brace_block, is_moving_out_of_bracket_block, is_moving_out_of_paren_block,
};
use crate::formatter::impl_::utils::CommaList;
use crate::formatter::processors::rs_trailing_comma_format_processor::RsTrailingCommaFormatProcessorExt;
use crate::framework::editor::Editor;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct RsCommaListElementUpDownMover;

impl RsCommaListElementUpDownMover {
    fn find_list_element(psi: &SyntaxElement) -> Option<SyntaxElement> {
        let mut child = psi.clone();
        let mut parent = psi.parent()?;
        loop {
            // Stop at block expressions inside comma-separated lists
            if parent.kind() == SyntaxKind::BLOCK_EXPR.raw() {
                return None;
            }
            let list = SyntaxKind::from_raw(parent.kind()).and_then(CommaList::for_element);
            if list.is_some_and(|it| it.is_element(&child)) {
                return Some(child);
            }
            let grand_parent = parent.parent()?;
            child = parent.into();
            parent = grand_parent;
        }
    }
}

impl RsLineMover for RsCommaListElementUpDownMover {
    fn find_movable_ancestor(
        &self,
        psi: &SyntaxElement,
        endpoint: RangeEndpoint,
    ) -> Option<SyntaxElement> {
        if psi.kind() == SyntaxKind::MATCH_ARM.raw() {
            return None;
        }
        if endpoint == RangeEndpoint::End && psi.kind() == SyntaxKind::COMMA.raw() {
            Self::find_list_element(&psi.prev_sibling_or_token()?)
        } else {
            Self::find_list_element(psi)
        }
    }

    fn fixup_sibling(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxElement> {
        if sibling.kind() == SyntaxKind::COMMA.raw() {
            first_non_white_element(
                if down {
                    sibling.next_sibling_or_token()
                } else {
                    sibling.prev_sibling_or_token()
                },
                down,
            )
        } else {
            Some(sibling.clone())
        }
    }

    fn find_target_element(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxElement> {
        if is_moving_out_of_paren_block(sibling, down)
            || is_moving_out_of_brace_block(sibling, down)
            || is_moving_out_of_bracket_block(sibling, down)
        {
            UpDownMoverTestMarks::MOVE_OUT_OF_BLOCK.hit();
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
        let mut syntax_editor: Option<SyntaxEditor> = None;
        let mut processed_lists: Vec<SyntaxNode> = Vec::new();
        for element in elements.into_iter().flatten() {
            let Some(list) = element.parent() else {
                continue;
            };
            let Some(comma_list) =
                SyntaxKind::from_raw(list.kind()).and_then(CommaList::for_element)
            else {
                continue;
            };
            if processed_lists.contains(&list)
                || !comma_list.is_element(&element)
                || !comma_list.is_on_same_line_as_last_element(&list, &element)
            {
                continue;
            }
            let syntax_editor =
                syntax_editor.get_or_insert_with(|| SyntaxEditor::new(list.clone()));
            if comma_list.add_trailing_comma_for_element(&list, syntax_editor) {
                processed_lists.push(list);
            }
        }
        let Some(syntax_editor) = syntax_editor else {
            return;
        };
        let edit = syntax_editor.finish_text_edit();
        if let Err(error) = editor.apply_edit(&edit) {
            tracing::error!("cannot add trailing commas: {error}");
            return;
        }
        if let Err(error) = editor.commit(db) {
            tracing::error!("cannot commit trailing commas: {error}");
        }
    }
}
