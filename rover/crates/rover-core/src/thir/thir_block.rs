//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/ThirBlock.kt

use crate::mir::schemas::MirSpan;
use crate::thir::{ThirExpr, ThirStatement};
use crate::types::regions::Scope;

#[derive(Debug, Clone)]
pub struct ThirBlock {
    pub region_scope: Scope,
    pub destruction_scope: Option<Scope>,
    pub statements: Vec<ThirStatement>,
    pub expr: Option<ThirExpr>,
    pub source: MirSpan,
}
