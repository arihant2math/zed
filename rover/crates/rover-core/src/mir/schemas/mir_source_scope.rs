//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirSourceScope.kt

use std::sync::Arc;

use crate::mir::schemas::MirSpan;
use crate::mir::with_index::WithIndex;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MirSourceScope {
    pub index: usize,
    pub span: MirSpan,
    pub parent_scope: Option<Arc<MirSourceScope>>,
}

impl MirSourceScope {
    pub fn new(
        index: usize,
        span: MirSpan,
        parent_scope: Option<MirSourceScope>,
    ) -> MirSourceScope {
        MirSourceScope {
            index,
            span,
            parent_scope: parent_scope.map(Arc::new),
        }
    }

    /// A placeholder scope; its index is `usize::MAX`, so it never names a scope of a body.
    pub fn fake() -> MirSourceScope {
        MirSourceScope::new(usize::MAX, MirSpan::Fake, None)
    }

    pub fn parent_scope(&self) -> Option<&MirSourceScope> {
        self.parent_scope.as_deref()
    }
}

impl WithIndex for MirSourceScope {
    fn index(&self) -> usize {
        self.index
    }
}
