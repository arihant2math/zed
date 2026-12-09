//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RustfmtCargoProjectAction.kt

use std::sync::Arc;

use rover_base::notifications::NotificationSink;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_cargo::toolchain::tools::Rustfmt;
use rover_db::RoverDb;

/// Reformats the whole Cargo project with `cargo fmt`.
#[derive(Debug, Clone, Copy, Default)]
pub struct RustfmtCargoProjectAction;

impl RustfmtCargoProjectAction {
    /// Whether the action is enabled: there is a Cargo project for `file`, the file the action
    /// is invoked on, and a toolchain to run rustfmt with.
    pub fn update(&self, db: &RoverDb, file: Option<&VfsPath>) -> bool {
        self.get_context(db, file).is_some()
    }

    /// Runs `cargo fmt` on the Cargo project of `file` and refreshes the files of the project.
    /// Missing rustfmt and failures are reported to `notifications`.
    pub fn action_performed(
        &self,
        db: &RoverDb,
        file: Option<&VfsPath>,
        notifications: &dyn NotificationSink,
    ) {
        todo!()
    }

    fn get_context(
        &self,
        db: &RoverDb,
        file: Option<&VfsPath>,
    ) -> Option<(Arc<CargoProject>, Rustfmt)> {
        todo!()
    }
}
