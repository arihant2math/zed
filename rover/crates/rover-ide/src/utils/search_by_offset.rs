//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/SearchByOffset.kt

use rover_base::text::TextSize;
use rover_core::macros::macro_expansion::{MacroExpansionContext, MacroExpansionRsMacroCallExt};
use rover_core::psi::element::{PsiElement, PsiNode};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsBlock, RsExpr, RsMacroCall, RsStmt};
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::token_type::RS_COMMENTS;

/// The expression at the caret `offset`: the expression at `offset` or the one right before
/// it, whichever is innermost.
pub fn find_expression_at_caret(
    db: &RoverDb,
    file: &RsFile,
    offset: TextSize,
) -> Option<PsiNode<RsExpr>> {
    let expr = expression_at_offset(db, file, offset);
    let expr_before = offset
        .checked_sub(TextSize::new(1))
        .and_then(|offset| expression_at_offset(db, file, offset));
    match (expr, expr_before) {
        (None, expr_before) => expr_before,
        (expr, None) => expr,
        (Some(expr), Some(expr_before)) => {
            if expr_before
                .syntax(db)
                .ancestors()
                .any(|node| node == expr.syntax(db))
            {
                Some(expr_before)
            } else {
                Some(expr)
            }
        }
    }
}

fn expression_at_offset(db: &RoverDb, file: &RsFile, offset: TextSize) -> Option<PsiNode<RsExpr>> {
    let token = find_element_at(db, file, offset)?;
    ancestor_or_self_expr(&SyntaxElement::Token(token))
}

/// The topmost expression that covers exactly the range from `start_offset` to `end_offset`,
/// ignoring surrounding whitespace.
pub fn find_expression_in_range(
    db: &RoverDb,
    file: &RsFile,
    start_offset: TextSize,
    end_offset: TextSize,
) -> Option<PsiNode<RsExpr>> {
    let (element1, element2) = file.get_element_range(db, start_offset, end_offset)?;
    let parent = find_common_parent(&element1.clone().into(), &element2.into())?;
    let expr = ancestor_or_self_expr(&parent)?;
    let deepest_first = expr.syntax(db).first_token();
    (deepest_first.as_ref() == Some(&element1)).then_some(expr)
}

/// The statements (mostly `RsStmt`s, comments and a trailing expression, but neither
/// attributes nor items) within the range from `start_offset` to `end_offset`.
pub fn find_statements_in_range(
    db: &RoverDb,
    file: &RsFile,
    start_offset: TextSize,
    end_offset: TextSize,
) -> Vec<SyntaxElement> {
    let Some((element1, element2)) = file.get_element_range(db, start_offset, end_offset) else {
        return Vec::new();
    };
    find_statements_in_range_psi_element(db, &element1.into(), &element2.into())
}

/// Like [`find_statements_in_range`], but a single expression or statement covering exactly
/// the range is found as well.
pub fn find_statements_or_expr_in_range(
    db: &RoverDb,
    file: &RsFile,
    start_offset: TextSize,
    end_offset: TextSize,
) -> Vec<SyntaxElement> {
    let Some((element1, element2)) = file.get_element_range(db, start_offset, end_offset) else {
        return Vec::new();
    };
    let (element1, element2) = (SyntaxElement::from(element1), SyntaxElement::from(element2));
    let Some(parent) = find_common_parent(&element1, &element2) else {
        return Vec::new();
    };

    let range = parent.text_range();
    if start_offset == range.start() && end_offset == range.end() {
        // The argument of a macro with hardcoded PSI (like `println!`) has the parents `RsExpr`
        // and `RsFormatMacroArg` with the same text range, and the `RsExpr` is the one to use.
        let most_distant_parent = ancestors_or_self(&parent)
            .filter(|node| {
                node.text_range() == range
                    && (RsExpr::can_cast(node.kind()) || RsStmt::can_cast(node.kind()))
            })
            .last();
        if let Some(node) = most_distant_parent {
            return vec![node.into()];
        }
    }

    find_statements_in_range_psi_element(db, &element1, &element2)
}

fn find_statements_in_range_psi_element(
    db: &RoverDb,
    element1: &SyntaxElement,
    element2: &SyntaxElement,
) -> Vec<SyntaxElement> {
    let Some(common_parent) = find_common_parent(element1, element2) else {
        return Vec::new();
    };
    let Some(parent) = ancestors_or_self(&common_parent).find_map(RsBlock::cast) else {
        return Vec::new();
    };
    let parent = parent.syntax();

    let real_start_offset = element1.text_range().start();
    let real_end_offset = element2.text_range().end();

    let checked_element1 = element1.get_topmost_parent_inside(parent);
    if real_start_offset != checked_element1.text_range().start() {
        return Vec::new();
    }

    let checked_element2 = element2.get_topmost_parent_inside(parent);
    if real_end_offset != checked_element2.text_range().end() {
        return Vec::new();
    }

    find_statements_in_range_unchecked(db, &checked_element1, &checked_element2)
}

fn find_statements_in_range_unchecked(
    db: &RoverDb,
    element1: &SyntaxElement,
    element2: &SyntaxElement,
) -> Vec<SyntaxElement> {
    let elements = collect_elements(
        element1,
        element2.next_sibling_or_token().as_ref(),
        |element| element.kind() != SyntaxKind::WHITE_SPACE.raw(),
    );

    let last = elements.len().saturating_sub(1);
    let is_allowed = |(idx, element): (usize, &SyntaxElement)| match element {
        SyntaxElement::Node(node) => {
            RsStmt::can_cast(node.kind())
                || RsMacroCall::cast(node.clone()).is_some_and(|call| {
                    PsiNode::new(call).expansion_context(db) == MacroExpansionContext::Stmt
                })
                || (idx == last && RsExpr::can_cast(node.kind()))
        }
        SyntaxElement::Token(token) => RS_COMMENTS.contains(token.kind()),
    };
    if elements.iter().enumerate().all(is_allowed) {
        elements
    } else {
        Vec::new()
    }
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
        let element1 = self.find_element_at_ignore_whitespace_before(db, start_offset)?;
        let element2 = self.find_element_at_ignore_whitespace_after(
            db,
            end_offset.checked_sub(TextSize::new(1))?,
        )?;

        // The elements have crossed, for instance when the selection is inside a single
        // whitespace block.
        if element1.text_range().start() >= element2.text_range().end() {
            return None;
        }

        Some((element1, element2))
    }

    fn find_element_at_ignore_whitespace_before(
        &self,
        db: &RoverDb,
        offset: TextSize,
    ) -> Option<SyntaxToken> {
        let element = find_element_at(db, self, offset)?;
        if is_whitespace(&element) {
            return find_element_at(db, self, element.text_range().end());
        }
        Some(element)
    }

    fn find_element_at_ignore_whitespace_after(
        &self,
        db: &RoverDb,
        offset: TextSize,
    ) -> Option<SyntaxToken> {
        let element = find_element_at(db, self, offset)?;
        if is_whitespace(&element) {
            return find_element_at(
                db,
                self,
                element.text_range().start().checked_sub(TextSize::new(1))?,
            );
        }
        Some(element)
    }
}

pub trait SearchByOffsetPsiElementExt {
    /// The child of `parent` this element is a descendant of (or the element itself if it is
    /// `parent`).
    fn get_topmost_parent_inside(&self, parent: &SyntaxNode) -> SyntaxElement;
}

impl SearchByOffsetPsiElementExt for SyntaxElement {
    fn get_topmost_parent_inside(&self, parent: &SyntaxNode) -> SyntaxElement {
        if self.as_node() == Some(parent) {
            return self.clone();
        }
        let mut element = self.clone();
        while let Some(element_parent) = element.parent() {
            if element_parent == *parent {
                break;
            }
            element = element_parent.into();
        }
        element
    }
}

/// The siblings from `start` up to `stop` (exclusive, or to the last sibling if `stop` is
/// `None`) that satisfy `pred`. `stop` must be a sibling of `start`.
pub fn collect_elements(
    start: &SyntaxElement,
    stop: Option<&SyntaxElement>,
    mut pred: impl FnMut(&SyntaxElement) -> bool,
) -> Vec<SyntaxElement> {
    debug_assert!(stop.is_none_or(|stop| start.parent() == stop.parent()));

    let mut elements = Vec::new();
    let mut current = start.clone();
    loop {
        let next = current.next_sibling_or_token();
        if pred(&current) {
            elements.push(current);
        }
        match next {
            Some(next) if Some(&next) != stop => current = next,
            _ => return elements,
        }
    }
}

fn is_whitespace(token: &SyntaxToken) -> bool {
    token.kind() == SyntaxKind::WHITE_SPACE.raw()
}

/// The leaf at `offset`, IntelliJ's `PsiFile.findElementAt`.
fn find_element_at(db: &RoverDb, file: &RsFile, offset: TextSize) -> Option<SyntaxToken> {
    let root = file.syntax(db);
    if offset >= root.text_range().end() {
        return None;
    }
    root.token_at_offset(offset).right_biased()
}

/// The element and its ancestors, innermost first.
fn ancestors_or_self(element: &SyntaxElement) -> Box<dyn Iterator<Item = SyntaxNode>> {
    match element {
        SyntaxElement::Node(node) => Box::new(node.ancestors()),
        SyntaxElement::Token(token) => Box::new(token.parent_ancestors()),
    }
}

fn ancestor_or_self_expr(element: &SyntaxElement) -> Option<PsiNode<RsExpr>> {
    ancestors_or_self(element)
        .find_map(RsExpr::cast)
        .map(PsiNode::new)
}

/// The innermost element containing both `element1` and `element2`, IntelliJ's
/// `PsiTreeUtil.findCommonParent`.
fn find_common_parent(element1: &SyntaxElement, element2: &SyntaxElement) -> Option<SyntaxElement> {
    if element1 == element2 {
        return Some(element1.clone());
    }
    let ancestors2: Vec<_> = ancestors_or_self(element2).collect();
    ancestors_or_self(element1)
        .find(|node| ancestors2.contains(node))
        .map(SyntaxElement::from)
}
