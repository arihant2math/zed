//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/BooleanExprSimplifier.kt

use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::BinaryOperator;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::types::ty::Ty;
use rover_core::utils::evaluation::ConstExprEvaluatorRsExprExt;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsLitExpr};

pub struct BooleanExprSimplifier<'db> {
    pub db: &'db RoverDb,
    factory: RsPsiFactory,
}

impl<'db> BooleanExprSimplifier<'db> {
    pub fn new(db: &'db RoverDb) -> BooleanExprSimplifier<'db> {
        BooleanExprSimplifier {
            db,
            factory: RsPsiFactory::new(),
        }
    }

    /// Simplifies a boolean expression if it can.
    ///
    /// Returns `None` if `expr` cannot be simplified, the simplified expression otherwise.
    pub fn simplify(&self, expr: &PsiNode<RsExpr>) -> Option<RsExpr> {
        todo!()
    }

    fn simplify_binary_operation(
        &self,
        op: BinaryOperator,
        const_: &RsLitExpr,
        expr: &RsExpr,
    ) -> Option<RsExpr> {
        todo!()
    }

    pub fn can_be_simplified(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
        todo!()
    }

    fn can_be_evaluated(db: &RoverDb, expr: &PsiNode<RsExpr>) -> bool {
        BooleanExprSimplifier::eval(db, expr).is_some()
    }

    fn eval(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Option<bool> {
        expr.evaluate(db, &Ty::bool(), None).as_bool()
    }
}
