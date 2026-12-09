//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsArrayType.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsArrayType;

use crate::psi::element::PsiNode;
use crate::psi::ext::PsiElementPsiNodeExt;
use crate::types::ty::{Ty, TyInteger};
use crate::utils::evaluation::ConstExprEvaluatorRsExprExt;

pub trait RsArrayTypeExt {
    /// Whether the type is a slice `[T]` rather than an array `[T; N]`.
    fn is_slice(&self, db: &RoverDb) -> bool;

    /// The evaluated size of an array type.
    fn array_size(&self, db: &RoverDb) -> Option<i64>;
}

impl RsArrayTypeExt for PsiNode<RsArrayType> {
    fn is_slice(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_slice,
            None => self.expr(db).is_none(),
        }
    }

    fn array_size(&self, db: &RoverDb) -> Option<i64> {
        self.expr(db)?
            .evaluate(db, &Ty::integer(TyInteger::USize), None)
            .as_long()
    }
}
