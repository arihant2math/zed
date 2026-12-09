//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsRunExternalLinterAction.kt

use rover_base::user_data::Key;
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_db::RoverDb;

/// Runs the external linter (`cargo check` or `cargo clippy`) inspection on the whole project.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsRunExternalLinterAction;

impl RsRunExternalLinterAction {
    /// The Cargo project the inspection run is restricted to, stored in the inspection context.
    pub const CARGO_PROJECT: Key<CargoProject> = Key::new("Cargo project");

    /// Runs the inspection; `file` is the file the action is invoked on, which selects the Cargo
    /// project if there are several.
    pub fn action_performed(&self, db: &RoverDb, file: Option<&VfsPath>) {
        todo!()
    }
}
