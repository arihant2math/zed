//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/NewCrateVersionAvailableInspection.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_ide::framework::annotator::{LocalInspection, RsProblemsHolder};
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::TomlValue;
use semver::Version;

use crate::crates::local::CargoRegistryCrate;
use crate::inspections::cargo_dependency_crate_visitor::DependencyCrate;
use crate::inspections::cargo_toml_inspection_tool_base::CargoTomlInspectionToolBase;
use crate::inspections::crate_version_inspection::CrateVersionInspection;
use crate::inspections::toml_local_inspection_tool_base::{TomlLocalInspectionToolBase, TomlVisitor};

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
        todo!()
    }
}

fn is_rust_stable(version: &Version) -> bool {
    version.pre.is_empty()
}
