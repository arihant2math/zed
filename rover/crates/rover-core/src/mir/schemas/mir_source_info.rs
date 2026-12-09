//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirSourceInfo.kt

use crate::mir::schemas::{MirSourceScope, MirSpan};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirSourceInfo {
    pub span: MirSpan,
    pub scope: MirSourceScope,
}

impl MirSourceInfo {
    pub fn new(span: MirSpan, scope: MirSourceScope) -> MirSourceInfo {
        MirSourceInfo { span, scope }
    }

    pub fn fake() -> MirSourceInfo {
        MirSourceInfo::new(MirSpan::Fake, MirSourceScope::fake())
    }
}
