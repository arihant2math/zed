//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsFunctionOrLambda.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsFunction, RsLambdaExpr, RsRetType, RsValueParameterList};

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    RsDocAndAttributeOwner, RsFunctionExt, RsLambdaExprExt, RsOuterAttributeOwner,
};

/// A function or a closure.
pub trait RsFunctionOrLambda: RsOuterAttributeOwner {
    fn value_parameter_list(&self, db: &RoverDb) -> Option<PsiNode<RsValueParameterList>>;

    fn ret_type(&self, db: &RoverDb) -> Option<PsiNode<RsRetType>>;
}

any_rs_enum! {
    $ dispatch_function_or_lambda;
    /// An IntelliJ-Rust `RsFunctionOrLambda`.
    AnyRsFunctionOrLambda {
        Function(RsFunction) = FUNCTION,
        LambdaExpr(RsLambdaExpr) = LAMBDA_EXPR,
    }
}

impl RsFunctionOrLambda for PsiNode<RsFunction> {
    fn value_parameter_list(&self, db: &RoverDb) -> Option<PsiNode<RsValueParameterList>> {
        PsiNode::<RsFunction>::value_parameter_list(self, db)
    }

    fn ret_type(&self, db: &RoverDb) -> Option<PsiNode<RsRetType>> {
        PsiNode::<RsFunction>::ret_type(self, db)
    }
}

impl RsFunctionOrLambda for PsiNode<RsLambdaExpr> {
    fn value_parameter_list(&self, db: &RoverDb) -> Option<PsiNode<RsValueParameterList>> {
        PsiNode::<RsLambdaExpr>::value_parameter_list(self, db)
    }

    fn ret_type(&self, db: &RoverDb) -> Option<PsiNode<RsRetType>> {
        PsiNode::<RsLambdaExpr>::ret_type(self, db)
    }
}

impl RsDocAndAttributeOwner for AnyRsFunctionOrLambda {}

impl RsOuterAttributeOwner for AnyRsFunctionOrLambda {}

impl RsFunctionOrLambda for AnyRsFunctionOrLambda {
    fn value_parameter_list(&self, db: &RoverDb) -> Option<PsiNode<RsValueParameterList>> {
        dispatch_function_or_lambda!(self, |it| RsFunctionOrLambda::value_parameter_list(it, db))
    }

    fn ret_type(&self, db: &RoverDb) -> Option<PsiNode<RsRetType>> {
        dispatch_function_or_lambda!(self, |it| RsFunctionOrLambda::ret_type(it, db))
    }
}

/// Implemented for the polymorphic set only: functions and closures have their own `is_async`.
pub trait RsFunctionOrLambdaExt: RsFunctionOrLambda {
    fn is_async(&self, db: &RoverDb) -> bool;
}

impl RsFunctionOrLambdaExt for AnyRsFunctionOrLambda {
    fn is_async(&self, db: &RoverDb) -> bool {
        match self {
            AnyRsFunctionOrLambda::Function(it) => RsFunctionExt::is_async(it, db),
            AnyRsFunctionOrLambda::LambdaExpr(it) => RsLambdaExprExt::is_async(it, db),
        }
    }
}
