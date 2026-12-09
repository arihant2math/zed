//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsBlockExpr.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsBlockExpr;

use crate::psi::element::PsiNode;
use crate::psi::ext::PsiElementPsiNodeExt;

pub trait RsBlockExprExt {
    fn is_unsafe(&self, db: &RoverDb) -> bool;

    fn is_async(&self, db: &RoverDb) -> bool;

    fn is_try(&self, db: &RoverDb) -> bool;

    fn is_const(&self, db: &RoverDb) -> bool;
}

impl RsBlockExprExt for PsiNode<RsBlockExpr> {
    fn is_unsafe(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_unsafe,
            None => has_token(self, db, SyntaxKind::UNSAFE),
        }
    }

    fn is_async(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_async,
            None => has_token(self, db, SyntaxKind::ASYNC),
        }
    }

    fn is_try(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_try,
            None => has_token(self, db, SyntaxKind::TRY),
        }
    }

    fn is_const(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_const,
            None => has_token(self, db, SyntaxKind::CONST),
        }
    }
}

fn has_token(block_expr: &PsiNode<RsBlockExpr>, db: &RoverDb, kind: SyntaxKind) -> bool {
    support::token(&block_expr.syntax(db), kind.raw()).is_some()
}
