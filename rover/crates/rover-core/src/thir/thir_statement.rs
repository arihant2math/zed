//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/ThirStatement.kt

use crate::thir::{ThirBlock, ThirExpr, ThirPat};
use crate::types::regions::Scope;

// https://github.com/rust-lang/rust/blob/f7b831ac8a897273f78b9f47165cf8e54066ce4b/compiler/rustc_middle/src/thir.rs#L197
#[derive(Debug, Clone)]
pub struct ThirStatement {
    pub destruction_scope: Option<Scope>,
    pub kind: ThirStatementKind,
}

#[derive(Debug, Clone)]
pub enum ThirStatementKind {
    Let {
        remainder_scope: Scope,
        init_scope: Scope,
        pattern: ThirPat,
        initializer: Option<ThirExpr>,
        else_block: Option<Box<ThirBlock>>,
    },
    Expr {
        scope: Scope,
        expr: ThirExpr,
    },
}

impl ThirStatement {
    pub fn new(destruction_scope: Option<Scope>, kind: ThirStatementKind) -> ThirStatement {
        ThirStatement {
            destruction_scope,
            kind,
        }
    }
}
