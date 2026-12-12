//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsBlock.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_db::cache::{CacheKey, CacheNs, Deps};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{
    RsBlock, RsExpr, RsExprStmt, RsMacroCall, RsStmt, RsTypeArgumentList,
};
use rover_syntax::red::SyntaxElement;

use crate::macros::rs_expanded_element::RsExpandedElement;
use crate::psi::element::{
    AnyRsElement, AnyRsItemElement, FromPsiNode, PsiElement, PsiNode, RsNode,
    is_expanded_element_kind,
};
use crate::psi::ext::{
    AnyRsDocAndAttributeOwner, PsiElementSyntaxElementExt, RsConstantExt,
    RsDocAndAttributeOwnerExt, RsMacroCallExt, RsStmtRsExprStmtExt,
};

const EXPANDED_STMTS_AND_TAIL_EXPR: CacheNs =
    CacheNs::new("org.rust.lang.core.psi.ext.EXPANDED_STMTS_AND_TAIL_EXPR");

/// The expanded statements of a block and its tail expression.
pub type ExpandedStmtsAndTailExpr = (Vec<PsiNode<RsStmt>>, Option<PsiNode<RsExpr>>);

pub trait RsBlockExt {
    /// The statements of the block, including those produced by macros and without
    /// cfg-disabled ones, and the tail expression. Cached until any PSI change.
    fn expanded_stmts_and_tail_expr(&self, db: &RoverDb) -> Arc<ExpandedStmtsAndTailExpr>;

    fn expanded_tail_expr(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>> {
        self.expanded_stmts_and_tail_expr(db).1.clone()
    }

    /// The last statement if it is an expression statement without a semicolon and without
    /// `#[cfg]` attributes.
    fn syntax_tail_stmt(&self, db: &RoverDb) -> Option<PsiNode<RsExprStmt>>;

    /// The tail statement if it is the only statement.
    fn single_tail_stmt(&self, db: &RoverDb) -> Option<PsiNode<RsExprStmt>>;

    /// The only statement of the block.
    fn single_stmt(&self, db: &RoverDb) -> Option<PsiNode<RsStmt>>;

    /// The statements and macro calls of the block, taken from stubs in constants and const
    /// arguments.
    fn stmts_and_macros(&self, db: &RoverDb) -> Vec<AnyRsElement>;
}

impl RsBlockExt for PsiNode<RsBlock> {
    fn expanded_stmts_and_tail_expr(&self, db: &RoverDb) -> Arc<ExpandedStmtsAndTailExpr> {
        db.cached(
            CacheKey::new(EXPANDED_STMTS_AND_TAIL_EXPR, self.node_key()),
            Deps::PSI_ANY,
            || Arc::new(do_get_expanded_stmts_and_tail_expr(db, self)),
        )
    }

    fn syntax_tail_stmt(&self, db: &RoverDb) -> Option<PsiNode<RsExprStmt>> {
        let rbrace = SyntaxElement::from(self.syntax_node(db).rbrace()?);
        let last_stmt = rbrace.get_prev_non_comment_sibling()?.into_node()?;
        let last_stmt = PsiNode::new(RsExprStmt::cast(last_stmt)?);
        (!last_stmt.has_semicolon(db) && !last_stmt.query_attributes(db).has_cfg_attr(db))
            .then_some(last_stmt)
    }

    fn single_tail_stmt(&self, db: &RoverDb) -> Option<PsiNode<RsExprStmt>> {
        let tail_stmt = self.syntax_tail_stmt(db)?;
        let prev = SyntaxElement::from(tail_stmt.syntax(db)).get_prev_non_comment_sibling()?;
        let lbrace = self.syntax_node(db).lbrace()?;
        (prev.as_token() == Some(&lbrace)).then_some(tail_stmt)
    }

    fn single_stmt(&self, db: &RoverDb) -> Option<PsiNode<RsStmt>> {
        let block = self.syntax_node(db);
        let lbrace = SyntaxElement::from(block.lbrace()?);
        let first_stmt = RsStmt::cast(lbrace.get_next_non_comment_sibling()?.into_node()?)?;
        let next =
            SyntaxElement::from(first_stmt.syntax().clone()).get_next_non_comment_sibling()?;
        (next.as_token() == block.rbrace().as_ref()).then(|| PsiNode::new(first_stmt))
    }

    fn stmts_and_macros(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        let stub = self
            .stub(db)
            .filter(|_| is_constant(db, self) || is_const_expr(db, self));
        let children: Vec<PsiNode<RsNode>> = match stub {
            Some(stub) => stub.children().filter_map(|child| child.psi()).collect(),
            None => self
                .syntax(db)
                .children()
                .map(|child| PsiNode::new(RsNode::from(child)))
                .collect(),
        };
        children
            .into_iter()
            .filter_map(AnyRsElement::from_psi_node)
            .collect()
    }
}

fn is_constant(db: &RoverDb, block: &PsiNode<RsBlock>) -> bool {
    match block.context_strict::<AnyRsItemElement>(db) {
        Some(AnyRsItemElement::Constant(constant)) => constant.is_const(db),
        _ => false,
    }
}

fn is_const_expr(db: &RoverDb, block: &PsiNode<RsBlock>) -> bool {
    block
        .context_strict::<PsiNode<RsTypeArgumentList>>(db)
        .is_some()
}

fn do_get_expanded_stmts_and_tail_expr(
    db: &RoverDb,
    block: &PsiNode<RsBlock>,
) -> (Vec<PsiNode<RsStmt>>, Option<PsiNode<RsExpr>>) {
    let mut stmts = Vec::new();
    process_expanded_stmts_internal(db, block, &mut |element| {
        if let Some(stmt) = element.cast::<PsiNode<RsStmt>>() {
            let exists_after_expansion = AnyRsDocAndAttributeOwner::from_psi_node(element.psi())
                .is_none_or(|owner| owner.exists_after_expansion_self(db));
            if exists_after_expansion {
                stmts.push(stmt);
            }
        }
        false
    });
    let tail_stmt = stmts
        .last()
        .and_then(|stmt| stmt.cast::<RsExprStmt>())
        .filter(|stmt| !stmt.has_semicolon(db))
        .filter(|stmt| {
            // If tail expr is expanded from a macro, we should check that this macro doesn't have
            // semicolon (`foo!();`), otherwise it's not a tail expr but a regular statement
            stmt.expanded_from_sequence(db).all(|call| {
                let Some(braces_kind) = call.braces_kind(db) else {
                    return false;
                };
                !braces_kind.needs_semicolon() || call.syntax_node(db).semicolon().is_none()
            })
        });
    match tail_stmt {
        Some(tail_stmt) => {
            stmts.pop();
            (stmts, tail_stmt.expr(db))
        }
        None => (stmts, None),
    }
}

/// Calls `processor` for the statements and the elements of the expansions of the macro calls
/// of the block until it returns `true`.
fn process_expanded_stmts_internal(
    db: &RoverDb,
    block: &PsiNode<RsBlock>,
    processor: &mut dyn FnMut(&AnyRsElement) -> bool,
) -> bool {
    block
        .stmts_and_macros(db)
        .iter()
        .any(|element| process_stmt(db, element, processor))
}

fn process_stmt(
    db: &RoverDb,
    element: &AnyRsElement,
    processor: &mut dyn FnMut(&AnyRsElement) -> bool,
) -> bool {
    if let Some(call) = element.cast::<PsiNode<RsMacroCall>>() {
        call.process_expansion_recursively(db, processor)
    } else if is_expanded_element_kind(element.raw_kind()) {
        processor(element)
    } else {
        false
    }
}
