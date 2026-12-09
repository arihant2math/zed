//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RefreshCargoProjectsAction.kt

use rover_db::RoverDb;

/// Reloads the Cargo projects, or discovers the toolchain and the Cargo projects if they are not
/// set up yet.
#[derive(Debug, Clone, Copy, Default)]
pub struct RefreshCargoProjectsAction;

impl RefreshCargoProjectsAction {
    /// Whether the action is enabled: a toolchain is configured and there is a Cargo project.
    pub fn update(&self, db: &RoverDb) -> bool {
        todo!()
    }

    pub fn action_performed(&self, db: &RoverDb) {
        todo!()
    }
}
