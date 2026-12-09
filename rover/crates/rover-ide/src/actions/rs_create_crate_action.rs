//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsCreateCrateAction.kt

use std::sync::Arc;

use anyhow::bail;
use camino::{Utf8Path, Utf8PathBuf};
use rover_base::cancel::CancellationToken;
use rover_base::vfs::{Vfs, VfsPath};
use rover_cargo::cargo::CargoConstants;
use rover_cargo::project::settings::{RustProjectSettingsService, toolchain};
use rover_cargo::toolchain::RsToolchainBase;
use rover_cargo::toolchain::tools::CargoExt;
use rover_db::RoverDb;

use crate::actions::rs_build_action::DbCargoProjectContext;
use crate::framework::refactoring::{CargoNewCrateData, CargoNewCrateUi};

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
        let Some(root) = file.and_then(|file| get_root_folder(db.vfs(), file)) else {
            return Ok(None);
        };
        let Some(toolchain) = db
            .try_service::<RustProjectSettingsService>()
            .and_then(|settings| toolchain(&settings))
        else {
            return Ok(None);
        };

        let data = CargoNewCrateData {
            parent_dir: root.to_string(),
        };
        match ui.select_cargo_crate_settings(data) {
            Some(settings) => {
                create_project(db, &toolchain, &root, &settings.crate_name, settings.binary)
            }
            None => Ok(None),
        }
    }
}

/// `file` if it is a directory, its parent directory otherwise.
fn get_root_folder(vfs: &Vfs, file: &VfsPath) -> Option<Utf8PathBuf> {
    let file = vfs.find_file(file)?;
    let directory = if file.is_directory() {
        file.path()
    } else {
        file.parent()?.path()
    };
    directory.as_local().map(Utf8Path::to_owned)
}

fn create_project(
    db: &RoverDb,
    toolchain: &Arc<dyn RsToolchainBase>,
    root: &Utf8Path,
    name: &str,
    binary: bool,
) -> anyhow::Result<Option<Utf8PathBuf>> {
    let cargo_projects = db.cargo_projects();
    let workspace_root = cargo_projects
        .as_ref()
        .and_then(|projects| projects.find_project_for_file(&VfsPath::new_local(root)))
        .and_then(|project| project.workspace_root_dir())
        .and_then(|dir| dir.as_local().map(Utf8Path::to_owned));
    let cargo = toolchain.cargo_or_wrapper(workspace_root.as_deref());

    let target_dir = root.join(name);
    if target_dir.exists() {
        bail!("directory already exists: {target_dir}");
    }
    let target_path = VfsPath::new_local(&target_dir);
    db.vfs().create_directory(&target_path)?;
    cargo.init(
        &DbCargoProjectContext::new(db),
        &CancellationToken::never(),
        &target_dir,
        name,
        binary,
        Some("none"),
    )?;
    db.vfs().refresh(&target_path);

    let manifest = target_dir.join(CargoConstants::MANIFEST_FILE);
    if !manifest.is_file() {
        return Ok(None);
    }
    if let Some(cargo_projects) = cargo_projects {
        cargo_projects.attach_cargo_project(&manifest);
    }
    Ok(Some(manifest))
}
