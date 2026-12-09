//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RsRunExternalLinterAction.kt

use rover_base::user_data::{Key, UserDataMap};
use rover_base::vfs::VfsPath;
use rover_cargo::project::model::CargoProject;
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;

use crate::inspections::RsExternalLinterInspection;
use crate::runconfig::utils::get_appropriate_cargo_project;

/// Runs the external linter (`cargo check` or `cargo clippy`) inspection on the whole project.
#[derive(Debug, Clone, Copy, Default)]
pub struct RsRunExternalLinterAction;

impl RsRunExternalLinterAction {
    /// The Cargo project the inspection run is restricted to, stored in the inspection context.
    pub const CARGO_PROJECT: Key<CargoProject> = Key::new("Cargo project");

    /// Runs the inspection; `file` is the file the action is invoked on, which selects the Cargo
    /// project if there are several.
    pub fn action_performed(&self, db: &RoverDb, file: Option<&VfsPath>) {
        let inspection = RsExternalLinterInspection;
        let inspection_context = UserDataMap::new();

        let Some(cargo_project) = get_appropriate_cargo_project(db, file, None) else {
            return;
        };
        let rust_files = project_rust_files(db, &cargo_project);
        inspection_context.put_arc(&Self::CARGO_PROJECT, cargo_project);

        inspection.inspection_started(&inspection_context);
        for rust_file in rust_files {
            inspection.check_file(db, &rust_file, &inspection_context);
        }
        let problems = inspection.inspection_finished(db, &inspection_context);
        let count: usize = problems.values().map(Vec::len).sum();
        tracing::info!(
            "external linter found {count} problems in {} files",
            problems.len()
        );
    }
}

/// The Rust files in the directory of `cargo_project`, except the ones in its `target`
/// directory and in hidden directories.
fn project_rust_files(db: &RoverDb, cargo_project: &CargoProject) -> Vec<RsFile> {
    let vfs = db.vfs();
    let Some(root) = cargo_project.root_dir().and_then(|root| vfs.file_id(&root)) else {
        return Vec::new();
    };
    let target_dir = cargo_project.working_directory().join("target");

    let mut files = Vec::new();
    let mut directories = vec![root];
    while let Some(directory) = directories.pop() {
        for child in vfs.children(directory) {
            let Some(path) = vfs.path(child) else {
                continue;
            };
            if vfs.is_directory(child) {
                let hidden = path.name().starts_with('.');
                if !hidden && path.as_local() != Some(target_dir.as_path()) {
                    directories.push(child);
                }
            } else if let Some(file) = RsFile::from_file_id(db, child) {
                files.push(file);
            }
        }
    }
    files
}
