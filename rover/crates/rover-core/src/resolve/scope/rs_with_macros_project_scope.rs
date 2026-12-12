//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/search/RsWithMacrosProjectScope.kt

use std::ops::Deref;

use rover_base::ids::FileId;
use rover_db::RoverDb;
use rover_db::index::{GlobalSearchScope, SourceRootKind};

/// A search scope that additionally contains the macro expansion files of the current project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsWithMacrosScope {
    scope: GlobalSearchScope,
}

impl RsWithMacrosScope {
    pub fn new(scope: GlobalSearchScope) -> RsWithMacrosScope {
        RsWithMacrosScope { scope }
    }

    pub fn scope(&self) -> &GlobalSearchScope {
        &self.scope
    }

    pub fn contains(&self, db: &RoverDb, file_id: FileId) -> bool {
        let kind = db.source_root(file_id);
        self.scope.contains(file_id, kind) || kind == SourceRootKind::MacroExpansion
    }

    pub fn to_global_search_scope(&self) -> GlobalSearchScope {
        match self.scope {
            GlobalSearchScope::All | GlobalSearchScope::WithMacros => GlobalSearchScope::WithMacros,
            _ => self.scope.clone(),
        }
    }
}

/// `GlobalSearchScope.allScope` extended with the macro expansion files of the current project.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsWithMacrosProjectScope(RsWithMacrosScope);

impl RsWithMacrosProjectScope {
    pub fn new() -> RsWithMacrosProjectScope {
        RsWithMacrosProjectScope(RsWithMacrosScope::new(GlobalSearchScope::All))
    }
}

impl Default for RsWithMacrosProjectScope {
    fn default() -> RsWithMacrosProjectScope {
        RsWithMacrosProjectScope::new()
    }
}

impl Deref for RsWithMacrosProjectScope {
    type Target = RsWithMacrosScope;

    fn deref(&self) -> &RsWithMacrosScope {
        &self.0
    }
}

impl From<RsWithMacrosScope> for GlobalSearchScope {
    fn from(scope: RsWithMacrosScope) -> GlobalSearchScope {
        scope.to_global_search_scope()
    }
}

impl From<RsWithMacrosProjectScope> for GlobalSearchScope {
    fn from(scope: RsWithMacrosProjectScope) -> GlobalSearchScope {
        scope.to_global_search_scope()
    }
}
