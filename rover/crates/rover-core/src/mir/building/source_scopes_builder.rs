//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/building/SourceScopesBuilder.kt

use crate::mir::schemas::{MirSourceScope, MirSpan};

#[derive(Debug, Clone)]
pub struct SourceScopesBuilder {
    pub source_scope: MirSourceScope,
    stack: Vec<MirSourceScope>,
}

impl SourceScopesBuilder {
    pub fn new(span: MirSpan) -> SourceScopesBuilder {
        let source_scope = MirSourceScope {
            index: 0,
            span,
            parent_scope: None,
        };
        SourceScopesBuilder {
            stack: vec![source_scope.clone()],
            source_scope,
        }
    }

    pub fn outermost(&self) -> &MirSourceScope {
        &self.stack[0]
    }

    pub fn new_source_scope(&mut self, span: MirSpan) -> MirSourceScope {
        let scope = MirSourceScope {
            index: self.stack.len(),
            span,
            parent_scope: Some(self.source_scope.clone().into()),
        };
        self.stack.push(scope.clone());
        scope
    }

    pub fn build(&self) -> Vec<MirSourceScope> {
        self.stack.clone()
    }
}
