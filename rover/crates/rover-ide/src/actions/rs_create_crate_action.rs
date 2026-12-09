//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsCreateCrateAction.kt

use std::sync::Arc;

use camino::{Utf8Path, Utf8PathBuf};
use rover_base::vfs::VfsPath;
use rover_cargo::toolchain::RsToolchainBase;
use rover_db::RoverDb;

use crate::framework::refactoring::CargoNewCrateUi;

/// Creates a new Cargo crate with `cargo init` in a directory of the project and attaches it as
/// a Cargo project.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsCreateCrateAction;

impl RsCreateCrateAction {
    /// Asks `ui` for the name and the kind of the crate and creates it in `file`, the directory
    /// the action is invoked on, or in the directory of `file` if it is a file. Returns the path
    /// to the manifest of the created crate, or `None` if nothing was created because there is
    /// no directory or toolchain, or the user cancelled.
    pub fn action_performed(
        &self,
        db: &RoverDb,
        file: Option<&VfsPath>,
        ui: &mut dyn CargoNewCrateUi,
    ) -> anyhow::Result<Option<Utf8PathBuf>> {
        todo!()
    }
}

fn get_root_folder(file: &VfsPath) -> Option<Utf8PathBuf> {
    todo!()
}

fn create_project(
    db: &RoverDb,
    toolchain: &Arc<dyn RsToolchainBase>,
    root: &Utf8Path,
    name: &str,
    binary: bool,
) -> anyhow::Result<Option<Utf8PathBuf>> {
    todo!()
}
