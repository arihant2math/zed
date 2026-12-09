//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/ReexpandMacrosAction.kt

use rover_db::RoverDb;

use crate::macros::macro_expansion_manager::macro_expansion_manager;

/// Drops all macro expansions of the project and expands all macros again.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReexpandMacrosAction;

impl ReexpandMacrosAction {
    pub fn action_performed(&self, db: &RoverDb) {
        macro_expansion_manager(db).reexpand(db);
    }
}
