//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/RsMacroExpansionCachesInvalidator.kt

use crate::macros::macro_expansion_manager::{MACRO_LOG, MacroExpansionManager};

/// Drops the macro expansion storage on "Invalidate Caches".
#[derive(Debug, Clone, Copy, Default)]
pub struct RsMacroExpansionCachesInvalidator;

impl RsMacroExpansionCachesInvalidator {
    pub fn invalidate_caches(&self) {
        if let Err(error) = MacroExpansionManager::invalidate_caches() {
            tracing::warn!(target: MACRO_LOG, "Failed to invalidate macro expansion caches: {error}");
        }
    }
}
