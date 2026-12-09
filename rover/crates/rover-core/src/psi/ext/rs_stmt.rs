//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsStmt.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBlock, RsExpr, RsExprStmt};
use rover_syntax::syntax_editor::SyntaxEditor;

use crate::psi::element::PsiNode;
use crate::psi::ext::{PsiElementPsiNodeExt, RsBlockExt};
use crate::psi::rs_psi_factory::RsPsiFactory;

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
        match self.green_stub(db) {
            Some(stub) => stub.has_semicolon,
            None => self.syntax_node(db).semicolon().is_some(),
        }
    }

    fn is_tail_stmt(&self, db: &RoverDb) -> bool {
        if self.has_semicolon(db) {
            return false;
        }
        let Some(block) = self.parent(db).and_then(|parent| parent.cast::<RsBlock>()) else {
            return false;
        };
        let expr = self.expr(db);
        expr.is_some() && block.expanded_tail_expr(db) == expr
    }

    fn add_semicolon(&self, db: &RoverDb, editor: &mut SyntaxEditor) {
        if self.has_semicolon(db) {
            return;
        }
        editor.append_child(&self.syntax(db), RsPsiFactory::new().create_semicolon());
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
