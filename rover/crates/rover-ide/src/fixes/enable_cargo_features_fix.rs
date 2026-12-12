//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/EnableCargoFeaturesFix.kt

use std::sync::Arc;

use rover_base::bundle::RsBundle;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{FeatureState, PackageFeature};
use rustc_hash::FxHashSet;

use crate::framework::action::{ActionContext, LocalQuickFix};

/// Enables Cargo features of a project.
pub struct EnableCargoFeaturesFix {
    cargo_project: Arc<CargoProject>,
    features: FxHashSet<PackageFeature>,
}

impl EnableCargoFeaturesFix {
    pub fn new(
        cargo_project: Arc<CargoProject>,
        features: FxHashSet<PackageFeature>,
    ) -> EnableCargoFeaturesFix {
        EnableCargoFeaturesFix {
            cargo_project,
            features,
        }
    }
}

impl LocalQuickFix for EnableCargoFeaturesFix {
    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.enable.features", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        if let Some(cargo_projects) = ctx.db.cargo_projects() {
            cargo_projects.modify_features(
                &self.cargo_project,
                &self.features,
                FeatureState::Enabled,
            );
        }
    }
}
