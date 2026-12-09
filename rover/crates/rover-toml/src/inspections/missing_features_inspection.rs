//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/MissingFeaturesInspection.kt

use std::sync::Arc;

use indexmap::IndexSet;
use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{Package, PackageFeature, Target};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_ide::framework::annotator::{
    LocalInspection, ProblemDescriptor, RsProblemsHolder,
};
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::toml_syntax::TomlFile;

/// Reports the features required by the dependencies of a workspace package, or by the target
/// of a Rust file, that are disabled, in both Rust files and `Cargo.toml`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MissingFeaturesInspection;

impl MissingFeaturesInspection {
    /// Inspects a Rust file or a `Cargo.toml` as a whole, IntelliJ's `checkFile`.
    pub fn check_file(&self, db: &RoverDb, file_id: FileId, is_on_the_fly: bool) -> Vec<ProblemDescriptor> {
        todo!()
    }

    fn check_cargo_toml_file(
        &self,
        db: &RoverDb,
        file_id: FileId,
        file: &TomlFile,
        is_on_the_fly: bool,
    ) -> Vec<ProblemDescriptor> {
        todo!()
    }

    fn check_rs_file(&self, db: &RoverDb, file: &RsFile, is_on_the_fly: bool) -> Vec<ProblemDescriptor> {
        todo!()
    }

    fn collect_missing_feature_for_target(&self, target: &Target) -> IndexSet<PackageFeature> {
        todo!()
    }

    fn collect_missing_features_for_package_with_missing_features(
        pkg: &Package,
        missing_features: &mut IndexSet<PackageFeature>,
    ) {
        todo!()
    }

    fn collect_missing_features_for_package(pkg: &Package) -> IndexSet<PackageFeature> {
        let mut missing_features = IndexSet::new();
        Self::collect_missing_features_for_package_with_missing_features(pkg, &mut missing_features);
        missing_features
    }

    fn create_problem_descriptors(
        missing_features: IndexSet<PackageFeature>,
        file: &SyntaxNode,
        is_on_the_fly: bool,
        cargo_project: Arc<CargoProject>,
    ) -> Vec<ProblemDescriptor> {
        todo!()
    }
}

impl LocalInspection for MissingFeaturesInspection {
    fn short_name(&self) -> &'static str {
        "MissingFeatures"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.missing.features.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        if !element.as_node().is_some_and(|node| node.is_root()) {
            return;
        }
        for problem in self.check_file(db, holder.file_id(), holder.is_on_the_fly()) {
            holder.holder.register_problem(problem);
        }
    }
}
