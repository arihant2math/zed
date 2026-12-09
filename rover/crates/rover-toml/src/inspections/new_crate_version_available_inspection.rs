//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/NewCrateVersionAvailableInspection.kt

use std::cmp::Ordering;

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_ide::framework::annotator::{LocalInspection, ProblemHighlightType, RsProblemsHolder};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::TomlValue;
use semver::Version;

use crate::crates::local::{CargoRegistryCrate, CrateVersionRequirement};
use crate::inspections::cargo_dependency_crate_visitor::DependencyCrate;
use crate::inspections::cargo_toml_inspection_tool_base::CargoTomlInspectionToolBase;
use crate::inspections::crate_version_inspection::CrateVersionInspection;
use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};
use crate::inspections::update_crate_version_fix::UpdateCrateVersionFix;
use crate::toml::util::UtilTomlValueExt;

/// Suggests to update a dependency whose version requirement does not match the newest stable
/// version of the crate.
#[derive(Debug, Clone, Copy, Default)]
pub struct NewCrateVersionAvailableInspection;

impl LocalInspection for NewCrateVersionAvailableInspection {
    fn short_name(&self) -> &'static str {
        "NewCrateVersionAvailable"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.new.crate.version.available.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for NewCrateVersionAvailableInspection {
    fn build_visitor_internal<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        self.build_cargo_toml_visitor_internal(db, holder, is_on_the_fly)
    }
}

impl CargoTomlInspectionToolBase for NewCrateVersionAvailableInspection {
    fn requires_local_crate_index(&self) -> bool {
        true
    }

    fn build_cargo_toml_visitor<'a>(
        &'a self,
        holder: &'a mut RsProblemsHolder<'_>,
    ) -> Box<dyn TomlVisitor + 'a> {
        self.build_crate_version_visitor(holder)
    }
}

impl CrateVersionInspection for NewCrateVersionAvailableInspection {
    fn handle_crate_version(
        &self,
        db: &RoverDb,
        dependency: &DependencyCrate,
        crate_: &CargoRegistryCrate,
        version_element: &TomlValue,
        holder: &mut RsProblemsHolder<'_>,
    ) {
        let Some(version_text) = version_element.string_value() else {
            return;
        };
        let Some(version_req) = CrateVersionRequirement::build(&version_text) else {
            return;
        };
        if version_req.is_pinned() {
            return;
        }

        let mut versions: Vec<Version> = crate_
            .versions
            .iter()
            .filter(|version| !version.is_yanked)
            .filter_map(|version| version.semantic_version())
            .collect();
        versions.sort_by(|a, b| b.cmp_precedence(a));

        let Some(highest_matching_version) =
            versions.iter().find(|version| version_req.matches(version))
        else {
            return;
        };
        let Some(newer_version) = versions.iter().find(|version| {
            is_rust_stable(version)
                && version.cmp_precedence(highest_matching_version) == Ordering::Greater
        }) else {
            return;
        };
        let newer_version = newer_version.to_string();

        holder.register_problem_with_highlight_type(
            db,
            &PsiNode::new(RsNode::from(version_element.syntax().clone())),
            RsBundle::message(
                "inspection.message.newer.version.available.for.crate",
                &[&dependency.crate_name, &newer_version],
            ),
            ProblemHighlightType::WeakWarning,
            vec![Box::new(UpdateCrateVersionFix::new(
                version_element.clone(),
                newer_version,
            ))],
        );
    }
}

fn is_rust_stable(version: &Version) -> bool {
    version.pre.is_empty()
}
