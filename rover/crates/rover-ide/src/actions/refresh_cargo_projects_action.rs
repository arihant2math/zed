//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/actions/RefreshCargoProjectsAction.kt

use rover_cargo::project::model::guess_and_setup_rust_project;
use rover_cargo::project::model::impl_::CargoProjectsServiceImpl;
use rover_cargo::project::settings::{RustProjectSettingsService, toolchain};
use rover_db::RoverDb;

use crate::runconfig::utils::has_cargo_project;

/// Reloads the Cargo projects, or discovers the toolchain and the Cargo projects if they are not
/// set up yet.
#[derive(Debug, Clone, Copy, Default)]
pub struct RefreshCargoProjectsAction;

impl RefreshCargoProjectsAction {
    /// Whether the action is enabled: a toolchain is configured and there is a Cargo project.
    pub fn update(&self, db: &RoverDb) -> bool {
        has_toolchain(db) && has_cargo_project(db)
    }

    pub fn action_performed(&self, db: &RoverDb) {
        if !has_toolchain(db) || !has_cargo_project(db) {
            if let Some(service) = db.try_service::<CargoProjectsServiceImpl>() {
                guess_and_setup_rust_project(&service, true);
            } else if let Some(cargo_projects) = db.cargo_projects() {
                cargo_projects.discover_and_refresh();
            }
        } else if let Some(cargo_projects) = db.cargo_projects() {
            cargo_projects.refresh_all_projects();
        }
    }
}

fn has_toolchain(db: &RoverDb) -> bool {
    db.try_service::<RustProjectSettingsService>()
        .and_then(|settings| toolchain(&settings))
        .is_some()
}
