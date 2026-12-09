//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/CrateVersionInvalidInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_ide::framework::annotator::{LocalInspection, ProblemHighlightType, RsProblemsHolder};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::TomlValue;

use crate::crates::local::{CargoRegistryCrate, CrateVersionRequirement};
use crate::inspections::cargo_dependency_crate_visitor::DependencyCrate;
use crate::inspections::cargo_toml_inspection_tool_base::CargoTomlInspectionToolBase;
use crate::inspections::crate_version_inspection::CrateVersionInspection;
use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};
use crate::toml::util::UtilTomlValueExt;

/// Reports invalid version requirements of dependencies and requirements matched by no version
/// or only by yanked versions.
#[derive(Debug, Clone, Copy, Default)]
pub struct CrateVersionInvalidInspection;

impl LocalInspection for CrateVersionInvalidInspection {
    fn short_name(&self) -> &'static str {
        "CrateVersionInvalid"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.crate.version.invalid.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for CrateVersionInvalidInspection {
    fn build_visitor_internal<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        self.build_cargo_toml_visitor_internal(db, holder, is_on_the_fly)
    }
}

impl CargoTomlInspectionToolBase for CrateVersionInvalidInspection {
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

impl CrateVersionInspection for CrateVersionInvalidInspection {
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
        let element = PsiNode::new(RsNode::from(version_element.syntax().clone()));

        let Some(version_req) = CrateVersionRequirement::build(&version_text) else {
            holder.register_problem_with_highlight_type(
                db,
                &element,
                RsBundle::message(
                    "inspection.message.invalid.version.requirement",
                    &[&version_text],
                ),
                ProblemHighlightType::WeakWarning,
                Vec::new(),
            );
            return;
        };

        let compatible_versions: Vec<_> = crate_
            .versions
            .iter()
            .filter(|version| {
                version
                    .semantic_version()
                    .is_some_and(|version| version_req.matches(&version))
            })
            .collect();

        if compatible_versions.is_empty() {
            holder.register_problem(
                db,
                &element,
                RsBundle::message(
                    "inspection.message.no.version.matching.found.for.crate",
                    &[&version_text, &dependency.crate_name],
                ),
                Vec::new(),
            );
        } else if compatible_versions.iter().all(|version| version.is_yanked) {
            holder.register_problem(
                db,
                &element,
                RsBundle::message(
                    "inspection.message.all.versions.matching.for.crate.are.yanked",
                    &[&version_text, &dependency.crate_name],
                ),
                Vec::new(),
            );
        }
    }
}
