//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/MissingFeaturesInspection.kt

use std::sync::Arc;

use indexmap::IndexSet;
use rover_base::bundle::RsBundle;
use rover_base::ids::FileId;
use rover_cargo::cargo::CargoConstants;
use rover_cargo::project::model::CargoProject;
use rover_cargo::project::workspace::{
    FeatureState, Package, PackageFeature, PackageOrigin, Target,
};
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{RsElementExt, RsElementFileIdExt};
use rover_core::psi::rs_file::RsFile;
use rover_db::RoverDb;
use rover_ide::fixes::enable_cargo_features_fix::EnableCargoFeaturesFix;
use rover_ide::framework::annotator::{
    LocalInspection, ProblemDescriptor, ProblemHighlightType, RsProblemsHolder,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::toml_syntax::TomlFile;

/// Reports the features required by the dependencies of a workspace package, or by the target
/// of a Rust file, that are disabled, in both Rust files and `Cargo.toml`.
#[derive(Debug, Clone, Copy, Default)]
pub struct MissingFeaturesInspection;

impl MissingFeaturesInspection {
    /// Inspects a Rust file or a `Cargo.toml` as a whole, IntelliJ's `checkFile`.
    pub fn check_file(
        &self,
        db: &RoverDb,
        file_id: FileId,
        is_on_the_fly: bool,
    ) -> Vec<ProblemDescriptor> {
        if let Some(file) = RsFile::from_file_id(db, file_id) {
            return self.check_rs_file(db, &file, is_on_the_fly);
        }
        let is_manifest = db
            .file_path(file_id)
            .is_some_and(|path| path.name() == CargoConstants::MANIFEST_FILE);
        if is_manifest && let Some(file) = db.parse_toml_file(file_id) {
            return self.check_cargo_toml_file(db, file_id, &file, is_on_the_fly);
        }
        Vec::new()
    }

    fn check_cargo_toml_file(
        &self,
        db: &RoverDb,
        file_id: FileId,
        file: &TomlFile,
        is_on_the_fly: bool,
    ) -> Vec<ProblemDescriptor> {
        let Some(cargo_project) = file_id.find_cargo_project(db) else {
            return Vec::new();
        };
        let manifest_directory = db.file_path(file_id).and_then(|path| path.parent());
        let Some(pkg) = file_id.find_cargo_package(db).filter(|pkg| {
            manifest_directory
                .as_ref()
                .and_then(|directory| directory.as_local())
                .is_some_and(|directory| directory == pkg.root_directory())
        }) else {
            return Vec::new();
        };
        let missing_features = Self::collect_missing_features_for_package(&pkg);

        Self::create_problem_descriptors(
            missing_features,
            file.syntax(),
            is_on_the_fly,
            cargo_project,
        )
    }

    fn check_rs_file(
        &self,
        db: &RoverDb,
        file: &RsFile,
        is_on_the_fly: bool,
    ) -> Vec<ProblemDescriptor> {
        let Some(cargo_project) = file.cargo_project(db) else {
            return Vec::new();
        };
        let Some(target) = file.containing_cargo_target(db) else {
            return Vec::new();
        };
        if target.pkg().origin() != PackageOrigin::Workspace {
            return Vec::new();
        }
        let missing_features = self.collect_missing_feature_for_target(&target);

        let root = file.syntax_node(db);
        Self::create_problem_descriptors(
            missing_features,
            root.syntax(),
            is_on_the_fly,
            cargo_project,
        )
    }

    fn collect_missing_feature_for_target(&self, target: &Target) -> IndexSet<PackageFeature> {
        let mut missing_features = IndexSet::new();

        Self::collect_missing_features_for_package_with_missing_features(
            target.pkg(),
            &mut missing_features,
        );

        let lib_target = target.pkg().lib_target();

        if lib_target.is_some_and(|lib_target| *target != lib_target) {
            for required_feature in target.required_features() {
                if target.pkg().feature_state().get(required_feature)
                    == Some(&FeatureState::Disabled)
                {
                    missing_features.insert(PackageFeature::new(
                        target.pkg().clone(),
                        required_feature.clone(),
                    ));
                }
            }
        }
        missing_features
    }

    fn collect_missing_features_for_package_with_missing_features(
        pkg: &Package,
        missing_features: &mut IndexSet<PackageFeature>,
    ) {
        for dep in pkg.dependencies() {
            let dep_pkg = dep.pkg();
            if dep_pkg.origin() != PackageOrigin::Workspace {
                continue;
            }
            for required_feature in dep.required_features() {
                if dep_pkg.feature_state().get(required_feature) == Some(&FeatureState::Disabled) {
                    missing_features.insert(PackageFeature::new(
                        dep_pkg.clone(),
                        required_feature.clone(),
                    ));
                }
            }
        }
    }

    fn collect_missing_features_for_package(pkg: &Package) -> IndexSet<PackageFeature> {
        let mut missing_features = IndexSet::new();
        Self::collect_missing_features_for_package_with_missing_features(
            pkg,
            &mut missing_features,
        );
        missing_features
    }

    fn create_problem_descriptors(
        missing_features: IndexSet<PackageFeature>,
        file: &SyntaxNode,
        is_on_the_fly: bool,
        cargo_project: Arc<CargoProject>,
    ) -> Vec<ProblemDescriptor> {
        if missing_features.is_empty() {
            return Vec::new();
        }
        let description = RsBundle::message(
            "inspection.message.missing.features",
            &[&missing_features
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
                .join(", ")],
        );
        let fix =
            EnableCargoFeaturesFix::new(cargo_project, missing_features.into_iter().collect());
        let mut problem = ProblemDescriptor::new(
            file.text_range(),
            description,
            ProblemHighlightType::Warning,
            vec![Box::new(fix)],
        );
        problem.element = Some(PsiNode::new(RsNode::from(file.clone())).node_key());
        problem.is_on_the_fly = is_on_the_fly;
        vec![problem]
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
