//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/SearchByOffset.kt

use rover_base::text::TextSize;
use rover_core::psi::element::PsiNode;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};

/// The expression at the caret `offset`: the expression at `offset` or the one right before
/// it, whichever is innermost.
pub fn find_expression_at_caret(
    db: &RoverDb,
    file: &RsFile,
    offset: TextSize,
) -> Option<PsiNode<RsExpr>> {
    todo!()
}

fn expression_at_offset(db: &RoverDb, file: &RsFile, offset: TextSize) -> Option<PsiNode<RsExpr>> {
    todo!()
}

/// The topmost expression that covers exactly the range from `start_offset` to `end_offset`,
/// ignoring surrounding whitespace.
pub fn find_expression_in_range(
    db: &RoverDb,
    file: &RsFile,
    start_offset: TextSize,
    end_offset: TextSize,
) -> Option<PsiNode<RsExpr>> {
    todo!()
}

/// The statements (mostly `RsStmt`s, comments and a trailing expression, but neither
/// attributes nor items) within the range from `start_offset` to `end_offset`.
pub fn find_statements_in_range(
    db: &RoverDb,
    file: &RsFile,
    start_offset: TextSize,
    end_offset: TextSize,
) -> Vec<SyntaxElement> {
    todo!()
}

/// Like [`find_statements_in_range`], but a single expression or statement covering exactly
/// the range is found as well.
pub fn find_statements_or_expr_in_range(
    db: &RoverDb,
    file: &RsFile,
    start_offset: TextSize,
    end_offset: TextSize,
) -> Vec<SyntaxElement> {
    todo!()
}

fn find_statements_in_range_psi_element(
    db: &RoverDb,
    element1: &SyntaxElement,
    element2: &SyntaxElement,
) -> Vec<SyntaxElement> {
    todo!()
}

fn find_statements_in_range_unchecked(
    db: &RoverDb,
    element1: &SyntaxElement,
    element2: &SyntaxElement,
) -> Vec<SyntaxElement> {
    todo!()
}

pub trait SearchByOffsetPsiFileExt {
    /// The first and the last leaf within the range from `start_offset` to `end_offset`,
    /// ignoring whitespace.
    fn get_element_range(
        &self,
        db: &RoverDb,
        start_offset: TextSize,
        end_offset: TextSize,
    ) -> Option<(SyntaxToken, SyntaxToken)>;

    /// The leaf at `offset`, or the leaf following it if it is whitespace.
    fn find_element_at_ignore_whitespace_before(
        &self,
        db: &RoverDb,
        offset: TextSize,
    ) -> Option<SyntaxToken>;

    /// The leaf at `offset`, or the leaf preceding it if it is whitespace.
    fn find_element_at_ignore_whitespace_after(
        &self,
        db: &RoverDb,
        offset: TextSize,
    ) -> Option<SyntaxToken>;
}

impl SearchByOffsetPsiFileExt for RsFile {
    fn get_element_range(
        &self,
        db: &RoverDb,
        start_offset: TextSize,
        end_offset: TextSize,
    ) -> Option<(SyntaxToken, SyntaxToken)> {
        todo!()
    }

    fn find_element_at_ignore_whitespace_before(
        &self,
        db: &RoverDb,
        offset: TextSize,
    ) -> Option<SyntaxToken> {
        todo!()
    }

    fn find_element_at_ignore_whitespace_after(
        &self,
        db: &RoverDb,
        offset: TextSize,
    ) -> Option<SyntaxToken> {
        todo!()
    }
}

pub trait SearchByOffsetPsiElementExt {
    /// The child of `parent` this element is a descendant of (or the element itself if it is
    /// `parent`).
    fn get_topmost_parent_inside(&self, parent: &SyntaxNode) -> SyntaxElement;
}

impl SearchByOffsetPsiElementExt for SyntaxElement {
    fn get_topmost_parent_inside(&self, parent: &SyntaxNode) -> SyntaxElement {
        todo!()
    }
}

/// The siblings from `start` up to `stop` (exclusive, or to the last sibling if `stop` is
/// `None`) that satisfy `pred`. `stop` must be a sibling of `start`.
pub fn collect_elements(
    start: &SyntaxElement,
    stop: Option<&SyntaxElement>,
    pred: impl FnMut(&SyntaxElement) -> bool,
) -> Vec<SyntaxElement> {
    todo!()
}
