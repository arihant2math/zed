//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/mover/RsLineMover.kt

use rover_base::openapiext::Testmark;
use rover_base::text::{LineCol, LineIndex, TextSize};
use rover_core::psi::element::PsiElement;
use rover_core::psi::rs_file::RsFileBase;
use rover_db::RoverDb;
use rover_db::edit::Document;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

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
    line_range_from_selection(editor, &LineIndex::new(editor.text()))
}

fn line_range_from_selection(editor: &Editor, line_index: &LineIndex) -> LineRange {
    let line_col = |offset: TextSize| {
        line_index
            .line_col(offset)
            .unwrap_or(LineCol { line: 0, col: 0 })
    };
    match editor.selection_range() {
        Some(selection) => {
            let start_line = line_col(selection.start()).line;
            let end = line_col(selection.end());
            let end_line = if end.col == 0 { end.line } else { end.line + 1 };
            LineRange::new(start_line, end_line)
        }
        None => {
            let start_line = line_col(editor.caret_offset()).line;
            LineRange::new(start_line, start_line + 1)
        }
    }
}

/// The first and last element of `range` in `file`, with whitespace skipped. Only available
/// for files backed by a syntax tree rather than by stubs.
pub fn get_element_range(
    editor: &mut Editor,
    file: &RsFileBase,
    range: &LineRange,
) -> Option<(SyntaxElement, SyntaxElement)> {
    let root = file.psi().as_ast()?.syntax().clone();
    element_range(&root, editor, range)
}

fn element_range(
    root: &SyntaxNode,
    editor: &Editor,
    range: &LineRange,
) -> Option<(SyntaxElement, SyntaxElement)> {
    let line_index = LineIndex::new(editor.text());
    let line_start = |line: u32| {
        line_index
            .line_range(line)
            .map_or(line_index.len(), |it| it.start())
    };
    let starting_element =
        first_non_white_element(leaf_at_offset(root, line_start(range.start_line)), true)?;
    let end_offset = line_start(range.end_line).checked_sub(TextSize::new(1))?;
    let ending_element = first_non_white_element(leaf_at_offset(root, end_offset), false)?;
    let ending_is_inside = is_ancestor_or_self(&starting_element, &ending_element);
    if ending_is_inside
        || starting_element.text_range().end() <= ending_element.text_range().start()
        || is_ancestor_or_self(&ending_element, &starting_element)
    {
        Some((starting_element, ending_element))
    } else {
        None
    }
}

fn is_ancestor_or_self(ancestor: &SyntaxElement, element: &SyntaxElement) -> bool {
    let mut current = Some(element.clone());
    while let Some(element) = current {
        if element == *ancestor {
            return true;
        }
        current = element.parent().map(SyntaxElement::from);
    }
    false
}

fn leaf_at_offset(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxElement> {
    if offset >= root.text_range().end() {
        return None;
    }
    root.token_at_offset(offset)
        .right_biased()
        .map(SyntaxElement::from)
}

/// The element covering the leaf at `offset`, or its neighbour in the `look_right` direction
/// if that leaf is whitespace.
pub fn first_non_white_element_at_offset(
    db: &RoverDb,
    file: &RsFileBase,
    offset: TextSize,
    look_right: bool,
) -> Option<SyntaxElement> {
    first_non_white_element(leaf_at_offset(&file.syntax(db), offset), look_right)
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
        if file.as_file().is_none() {
            return false;
        }
        let mut document = editor.document().clone();
        if !check_line_mover_available(editor, &mut document, info, down) {
            return false;
        }
        let Some(original_range) = info.to_move.clone() else {
            return false;
        };
        let Some((first, last)) = element_range(&file.syntax(db), editor, &original_range) else {
            return false;
        };

        let Some(first_item) = self.find_movable_ancestor(&first, RangeEndpoint::Start) else {
            return false;
        };
        let Some(last_item) = self.find_movable_ancestor(&last, RangeEndpoint::End) else {
            return false;
        };

        if !self.can_apply(&first_item, &last_item) {
            info.to_move2 = None;
            return true;
        }

        let sibling = first_non_white_element(
            if down {
                last_item.next_sibling_or_token()
            } else {
                first_item.prev_sibling_or_token()
            },
            down,
        )
        .and_then(|sibling| self.fixup_sibling(&sibling, down));
        // Either reached last sibling, or jumped over multi-line whitespace
        let Some(sibling) = sibling else {
            info.to_move2 = None;
            return true;
        };

        let mut source_range = LineRange::for_elements(&mut document, &first_item, &last_item);
        source_range.first_element = Some(first_item);
        source_range.last_element = Some(last_item);

        let whitespace = self.find_target_whitespace(&sibling, down);

        // In some cases (e.g. `RsStatementUpDownMover`) we don't want to jump over whitespaces
        if let Some(whitespace) = whitespace {
            let near_line = if down {
                source_range.end_line
            } else {
                source_range.start_line.saturating_sub(1)
            };
            let mut target_range = LineRange::new(near_line, near_line + 1);
            target_range.first_element = Some(whitespace.into());
            info.to_move2 = Some(target_range);
        } else {
            info.to_move2 = self.find_target_element(&sibling, down).map(|target| {
                let mut target_range = LineRange::for_element(&mut document, &target);
                target_range.first_element = Some(target);
                target_range
            });
        }
        info.to_move = Some(source_range);
        true
    }

    fn before_move(&self, db: &RoverDb, editor: &mut Editor, info: &mut MoveInfo, down: bool) {
        RsLineMover::before_move(self, db, editor, info, down)
    }
}

/// IntelliJ's `LineMover.checkLineMoverAvailable`.
fn check_line_mover_available(
    editor: &Editor,
    document: &mut Document,
    info: &mut MoveInfo,
    down: bool,
) -> bool {
    let line_index = document.line_index();
    let range = line_range_from_selection(editor, &line_index);

    let max_line_pos = line_index
        .line_col(document.len())
        .unwrap_or(LineCol { line: 0, col: 0 });
    let max_line = if max_line_pos.col == 0 {
        max_line_pos.line
    } else {
        max_line_pos.line + 1
    };
    if range.start_line == 0 && !down {
        return false;
    }
    if range.end_line >= max_line && down {
        return false;
    }

    let near_line = if down { range.end_line } else { range.start_line - 1 };
    info.to_move = Some(range);
    info.to_move2 = Some(LineRange::new(near_line, near_line + 1));
    true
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
