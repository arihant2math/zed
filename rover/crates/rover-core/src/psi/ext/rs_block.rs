//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsBlock.kt

use std::sync::Arc;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsExpr, RsExprStmt, RsStmt};

use crate::psi::element::{AnyRsElement, PsiNode};

pub trait RsBlockExt {
    /// The statements of the block, including those produced by macros and without
    /// cfg-disabled ones, and the tail expression. Cached until any PSI change.
    fn expanded_stmts_and_tail_expr(
        &self,
        db: &RoverDb,
    ) -> Arc<(Vec<PsiNode<RsStmt>>, Option<PsiNode<RsExpr>>)>;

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
    fn expanded_stmts_and_tail_expr(
        &self,
        db: &RoverDb,
    ) -> Arc<(Vec<PsiNode<RsStmt>>, Option<PsiNode<RsExpr>>)> {
        todo!()
    }

    fn syntax_tail_stmt(&self, db: &RoverDb) -> Option<PsiNode<RsExprStmt>> {
        todo!()
    }

    fn single_tail_stmt(&self, db: &RoverDb) -> Option<PsiNode<RsExprStmt>> {
        todo!()
    }

    fn single_stmt(&self, db: &RoverDb) -> Option<PsiNode<RsStmt>> {
        todo!()
    }

    fn stmts_and_macros(&self, db: &RoverDb) -> Vec<AnyRsElement> {
        todo!()
    }
}

fn do_get_expanded_stmts_and_tail_expr(
    db: &RoverDb,
    block: &PsiNode<RsBlock>,
) -> (Vec<PsiNode<RsStmt>>, Option<PsiNode<RsExpr>>) {
    todo!()
}

/// Calls `processor` for the statements and the elements of the expansions of the macro calls
/// of the block until it returns `true`.
fn process_expanded_stmts_internal(
    db: &RoverDb,
    block: &PsiNode<RsBlock>,
    processor: &mut dyn FnMut(&AnyRsElement) -> bool,
) -> bool {
    todo!()
}
