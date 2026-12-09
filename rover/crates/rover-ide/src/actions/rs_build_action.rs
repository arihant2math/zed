//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsBuildAction.kt

use rover_db::RoverDb;

/// Builds all Cargo projects of the workspace.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsBuildAction;

impl RsBuildAction {
    pub fn action_performed(&self, db: &RoverDb) {
        self.perform_for_context(db);
    }

    pub fn perform_for_context(&self, db: &RoverDb) {
        todo!()
    }

    /// Whether the action is enabled: there is a Cargo project to build.
    pub fn update(&self, db: &RoverDb) -> bool {
        todo!()
    }
}
