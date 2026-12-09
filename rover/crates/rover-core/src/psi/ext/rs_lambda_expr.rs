//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLambdaExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsLambdaExpr, RsValueParameter};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::types::ty::Ty;

pub trait RsLambdaExprExt {
    /// The `async` keyword.
    fn async_(&self, db: &RoverDb) -> Option<SyntaxToken>;

    fn is_async(&self, db: &RoverDb) -> bool {
        self.async_(db).is_some()
    }

    fn is_const(&self, db: &RoverDb) -> bool;

    fn value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>>;

    /// The return type of the inferred closure type.
    fn return_type(&self, db: &RoverDb) -> Option<Ty>;
}

impl RsLambdaExprExt for PsiNode<RsLambdaExpr> {
    fn async_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn is_const(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn value_parameters(&self, db: &RoverDb) -> Vec<PsiNode<RsValueParameter>> {
        self.value_parameter_list(db)
            .map(|list| list.value_parameter_list(db))
            .unwrap_or_default()
    }

    fn return_type(&self, db: &RoverDb) -> Option<Ty> {
        todo!()
    }
}
