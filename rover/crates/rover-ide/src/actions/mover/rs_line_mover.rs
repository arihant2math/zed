//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/mover/RsLineMover.kt

use rover_base::openapiext::Testmark;
use rover_base::text::TextSize;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxToken};

use crate::framework::editor::{Editor, RangeMarkerId};

/// A range of lines `start_line..end_line` of a document together with the elements it was
/// computed from, IntelliJ's `LineRange`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineRange {
    pub start_line: u32,
    pub end_line: u32,
    pub first_element: Option<SyntaxElement>,
    pub last_element: Option<SyntaxElement>,
}

impl LineRange {
    pub fn new(start_line: u32, end_line: u32) -> LineRange {
        debug_assert!(start_line <= end_line, "start > end: start={start_line}; end={end_line}");
        LineRange {
            start_line,
            end_line,
            first_element: None,
            last_element: None,
        }
    }

    pub fn for_elements(
        document: &mut Document,
        start_element: &SyntaxElement,
        end_element: &SyntaxElement,
    ) -> LineRange {
        let start_line = document
            .line_number(start_element.text_range().start())
            .unwrap_or_default();
        let end_line = document
            .line_number(end_element.text_range().end())
            .unwrap_or_default();
        LineRange::new(start_line, end_line + 1)
    }

    pub fn for_element(document: &mut Document, element: &SyntaxElement) -> LineRange {
        LineRange::for_elements(document, element, element)
    }

    pub fn contains_line(&self, line_number: u32) -> bool {
        self.start_line <= line_number && self.end_line > line_number
    }

    pub fn contains(&self, range: &LineRange) -> bool {
        self.start_line <= range.start_line && self.end_line >= range.end_line
    }
}

/// The state shared by the movers while they decide how to move lines, IntelliJ's
/// `StatementUpDownMover.MoveInfo`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoveInfo {
    /// The source line range.
    pub to_move: Option<LineRange>,
    /// The target line range, or `None` if the move is not available.
    pub to_move2: Option<LineRange>,
    pub range1: Option<RangeMarkerId>,
    pub range2: Option<RangeMarkerId>,
    pub indent_source: bool,
    pub indent_target: bool,
}

impl Default for MoveInfo {
    fn default() -> MoveInfo {
        MoveInfo {
            to_move: None,
            to_move2: None,
            range1: None,
            range2: None,
            indent_source: false,
            indent_target: true,
        }
    }
}

impl MoveInfo {
    /// Use this method in [`StatementUpDownMover::check_available`]. Returns `true` to suppress
    /// further movers processing.
    pub fn prohibit_move(&mut self) -> bool {
        self.to_move2 = None;
        true
    }
}

/// IntelliJ's `StatementUpDownMover`: a strategy for moving the selected lines up and down.
pub trait StatementUpDownMover: Send + Sync {
    fn check_available(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        file: &RsFileBase,
        info: &mut MoveInfo,
        down: bool,
    ) -> bool;

    fn before_move(&self, db: &RoverDb, editor: &mut Editor, info: &mut MoveInfo, down: bool) {}

    fn after_move(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        file: &RsFileBase,
        info: &mut MoveInfo,
        down: bool,
    ) {
    }
}

/// The offset of the start of `line`, or the end of the document for the line after the last.
pub fn get_line_start_safe_offset(document: &mut Document, line: u32) -> TextSize {
    if line == document.line_count() {
        document.len()
    } else {
        document.line_start_offset(line).unwrap_or_else(|| document.len())
    }
}

/// The lines covered by the selection of the editor, or the caret line if there is none.
pub fn get_line_range_from_selection(editor: &mut Editor) -> LineRange {
    todo!()
}

/// The first and last element of `range` in `file`, with whitespace skipped.
pub fn get_element_range(
    editor: &mut Editor,
    file: &RsFileBase,
    range: &LineRange,
) -> Option<(SyntaxElement, SyntaxElement)> {
    todo!()
}

/// The element covering the leaf at `offset`, or its neighbour in the `look_right` direction
/// if that leaf is whitespace.
pub fn first_non_white_element_at_offset(
    db: &RoverDb,
    file: &RsFileBase,
    offset: TextSize,
    look_right: bool,
) -> Option<SyntaxElement> {
    todo!()
}

pub fn first_non_white_element(
    element: Option<SyntaxElement>,
    look_right: bool,
) -> Option<SyntaxElement> {
    let element = element?;
    if element.kind() == SyntaxKind::WHITE_SPACE.raw() {
        if look_right {
            element.next_sibling_or_token()
        } else {
            element.prev_sibling_or_token()
        }
    } else {
        Some(element)
    }
}

/// The part of a [`LineRange`] a mover looks for a movable element at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RangeEndpoint {
    Start,
    End,
}

/// The base of the Rust movers: finds the movable elements around the selection and the element
/// to swap them with. Every implementation is a [`StatementUpDownMover`].
pub trait RsLineMover: Send + Sync {
    fn find_movable_ancestor(
        &self,
        psi: &SyntaxElement,
        endpoint: RangeEndpoint,
    ) -> Option<SyntaxElement>;

    fn find_target_element(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxElement>;

    fn fixup_sibling(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxElement> {
        Some(sibling.clone())
    }

    fn can_apply(
        &self,
        first_movable_element: &SyntaxElement,
        second_movable_element: &SyntaxElement,
    ) -> bool {
        true
    }

    /// In some cases (e.g. [`RsStatementUpDownMover`](super::RsStatementUpDownMover)) the mover
    /// must not jump over whitespace.
    fn find_target_whitespace(&self, sibling: &SyntaxElement, down: bool) -> Option<SyntaxToken> {
        None
    }

    fn before_move(&self, db: &RoverDb, editor: &mut Editor, info: &mut MoveInfo, down: bool) {}
}

impl<T: RsLineMover> StatementUpDownMover for T {
    fn check_available(
        &self,
        db: &RoverDb,
        editor: &mut Editor,
        file: &RsFileBase,
        info: &mut MoveInfo,
        down: bool,
    ) -> bool {
        todo!()
    }

    fn before_move(&self, db: &RoverDb, editor: &mut Editor, info: &mut MoveInfo, down: bool) {
        RsLineMover::before_move(self, db, editor, info, down)
    }
}

pub fn is_moving_out_of_brace_block(sibling: &SyntaxElement, down: bool) -> bool {
    sibling.kind() == if down { SyntaxKind::RBRACE } else { SyntaxKind::LBRACE }.raw()
}

pub fn is_moving_out_of_paren_block(sibling: &SyntaxElement, down: bool) -> bool {
    sibling.kind() == if down { SyntaxKind::RPAREN } else { SyntaxKind::LPAREN }.raw()
}

pub fn is_moving_out_of_bracket_block(sibling: &SyntaxElement, down: bool) -> bool {
    sibling.kind() == if down { SyntaxKind::RBRACK } else { SyntaxKind::LBRACK }.raw()
}

pub fn is_moving_out_of_function_body(sibling: &SyntaxElement, down: bool) -> bool {
    is_moving_out_of_brace_block(sibling, down)
        && sibling
            .parent()
            .and_then(|it| it.parent())
            .is_some_and(|it| it.kind() == SyntaxKind::FUNCTION.raw())
}

pub fn is_moving_out_of_match_arm_block(sibling: &SyntaxElement, down: bool) -> bool {
    is_moving_out_of_brace_block(sibling, down)
        && sibling
            .parent()
            .and_then(|it| it.parent())
            .and_then(|it| it.parent())
            .is_some_and(|it| it.kind() == SyntaxKind::MATCH_ARM.raw())
}

pub fn is_moving_out_of_block_expr_inside_arg_list(sibling: &SyntaxElement, down: bool) -> bool {
    if !is_moving_out_of_brace_block(sibling, down) {
        return false;
    }
    let Some(block_expr) = sibling
        .parent()
        .and_then(|it| it.ancestors().find(|it| it.kind() == SyntaxKind::BLOCK_EXPR.raw()))
    else {
        return false;
    };
    block_expr
        .ancestors()
        .skip(1)
        .any(|it| it.kind() == SyntaxKind::VALUE_ARGUMENT_LIST.raw())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UpDownMoverTestMarks;

impl UpDownMoverTestMarks {
    pub const MOVE_OUT_OF_IMPL: Testmark = Testmark::new("MoveOutOfImpl");
    pub const MOVE_OUT_OF_MATCH: Testmark = Testmark::new("MoveOutOfMatch");
    pub const MOVE_OUT_OF_BODY: Testmark = Testmark::new("MoveOutOfBody");
    pub const MOVE_OUT_OF_BLOCK: Testmark = Testmark::new("MoveOutOfBlock");
}
