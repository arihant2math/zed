//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/Thir.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstant, RsFunction};

use crate::psi::element::PsiNode;
use crate::thir::{ThirExpr, ThirParam};

#[derive(Debug, Clone)]
pub struct Thir {
    pub expr: ThirExpr,
    pub params: Vec<ThirParam>,
}

impl Thir {
    pub fn from_rs_constant(db: &RoverDb, constant: &PsiNode<RsConstant>) -> Result<Thir, ThirError> {
        todo!()
    }

    pub fn from_rs_function(db: &RoverDb, function: &PsiNode<RsFunction>) -> Result<Thir, ThirError> {
        todo!()
    }

    fn explicit_params(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
    ) -> Result<Vec<ThirParam>, ThirError> {
        todo!()
    }
}

/// THIR can't be built for a body: either it uses a construct that isn't supported yet, or the
/// code is malformed (unresolved references, missing children, unexpected types).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ThirError {
    #[error("not implemented: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Malformed(String),
}
