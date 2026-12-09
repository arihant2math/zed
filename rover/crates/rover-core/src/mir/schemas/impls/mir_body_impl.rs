//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/impls/MirBodyImpl.kt

use crate::mir::schemas::impls::MirBasicBlockImpl;
use crate::mir::schemas::{MirBody, MirLocal, MirSourceScope, MirSpan, MirVarDebugInfo};
use crate::psi::element::AnyRsElement;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirBodyImpl {
    pub source_element: AnyRsElement,
    pub basic_blocks: Vec<MirBasicBlockImpl>,
    pub local_decls: Vec<MirLocal>,
    pub span: MirSpan,
    pub source_scopes: Vec<MirSourceScope>,
    pub arg_count: usize,
    pub var_debug_info: Vec<MirVarDebugInfo>,
}

impl MirBody for MirBodyImpl {
    type BasicBlock = MirBasicBlockImpl;

    fn source_element(&self) -> &AnyRsElement {
        &self.source_element
    }

    fn basic_blocks(&self) -> &[MirBasicBlockImpl] {
        &self.basic_blocks
    }

    fn local_decls(&self) -> &[MirLocal] {
        &self.local_decls
    }

    fn span(&self) -> &MirSpan {
        &self.span
    }

    fn source_scopes(&self) -> &[MirSourceScope] {
        &self.source_scopes
    }

    fn arg_count(&self) -> usize {
        self.arg_count
    }

    fn var_debug_info(&self) -> &[MirVarDebugInfo] {
        &self.var_debug_info
    }
}
