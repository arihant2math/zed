//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsArrayExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsArrayExpr, RsExpr};

use crate::psi::element::PsiNode;

pub trait RsArrayExprExt {
    /// The initializer of `[initializer; size]`.
    fn initializer(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>>;

    /// The size of `[initializer; size]`.
    fn size_expr(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>>;

    /// The elements of `[a, b, c]`, `None` for `[initializer; size]`.
    fn array_elements(&self, db: &RoverDb) -> Option<Vec<PsiNode<RsExpr>>>;
}

impl RsArrayExprExt for PsiNode<RsArrayExpr> {
    fn initializer(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>> {
        let [initializer, _size] = repeat_array_exprs(db, self)?;
        Some(initializer)
    }

    fn size_expr(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>> {
        let [_initializer, size] = repeat_array_exprs(db, self)?;
        Some(size)
    }

    fn array_elements(&self, db: &RoverDb) -> Option<Vec<PsiNode<RsExpr>>> {
        if has_semicolon(db, self) {
            None
        } else {
            Some(self.expr_list(db))
        }
    }
}

fn has_semicolon(db: &RoverDb, array: &PsiNode<RsArrayExpr>) -> bool {
    array.syntax_node(db).semicolon().is_some()
}

/// The initializer and the size of `[initializer; size]`.
fn repeat_array_exprs(db: &RoverDb, array: &PsiNode<RsArrayExpr>) -> Option<[PsiNode<RsExpr>; 2]> {
    if !has_semicolon(db, array) {
        return None;
    }
    array.expr_list(db).try_into().ok()
}
