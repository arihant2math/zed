//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsStmt.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsExprStmt};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::PsiNode;

pub trait RsStmtRsExprStmtExt {
    /// Whether the statement ends with `;`, from the stub when available.
    fn has_semicolon(&self, db: &RoverDb) -> bool;

    /// Whether the expression of the statement is the tail expression of its block.
    fn is_tail_stmt(&self, db: &RoverDb) -> bool;

    /// Adds `;` after the statement if it has none.
    fn add_semicolon(&self, db: &RoverDb, editor: &mut SyntaxEditor);

    /// Adds `;` after the statement if its expression needs one.
    fn add_semicolon_if_needed(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        if self.needs_semicolon(db) {
            self.add_semicolon(db, editor);
        }
    }

    /// Whether the expression is not block-like: not a `while`, `if`, `for`, `loop` or
    /// `match`.
    fn needs_semicolon(&self, db: &RoverDb) -> bool;
}

impl RsStmtRsExprStmtExt for PsiNode<RsExprStmt> {
    fn has_semicolon(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_tail_stmt(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn add_semicolon(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        todo!()
    }

    fn needs_semicolon(&self, db: &RoverDb) -> bool {
        self.expr(db)
            .is_some_and(|expr| expr_needs_semicolon(&expr))
    }
}

fn expr_needs_semicolon(expr: &PsiNode<RsExpr>) -> bool {
    use rover_syntax::generated::SyntaxKind::*;

    !matches!(
        expr.kind(),
        WHILE_EXPR | IF_EXPR | FOR_EXPR | LOOP_EXPR | MATCH_EXPR
    )
}
