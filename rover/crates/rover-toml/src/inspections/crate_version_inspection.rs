//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/CrateVersionInspection.kt

use rover_db::RoverDb;
use rover_ide::framework::annotator::RsProblemsHolder;
use rover_syntax::toml_syntax::TomlValue;

use crate::crates::local::{CargoRegistryCrate, CratesLocalIndexService};
use crate::inspections::cargo_dependency_crate_visitor::{
    CargoDependencyCrateVisitor, DependencyCrate,
};
use crate::inspections::cargo_toml_inspection_tool_base::CargoTomlInspectionToolBase;
use crate::inspections::toml_local_inspection_tool_base::TomlVisitor;

/// An inspection of the versions of the crates.io dependencies of a `Cargo.toml`, checked
/// against the local crates index.
///
/// Implementors return `true` from [`CargoTomlInspectionToolBase::requires_local_crate_index`]
/// and forward [`CargoTomlInspectionToolBase::build_cargo_toml_visitor`] to
/// [`CrateVersionInspection::build_crate_version_visitor`].
pub trait CrateVersionInspection: CargoTomlInspectionToolBase {
    fn handle_crate_version(
        &self,
        db: &RoverDb,
        dependency: &DependencyCrate,
        crate_: &CargoRegistryCrate,
        version_element: &TomlValue,
        holder: &mut RsProblemsHolder<'_>,
    );

    fn build_crate_version_visitor<'a>(
        &'a self,
        holder: &'a mut RsProblemsHolder<'_>,
    ) -> Box<dyn TomlVisitor + 'a> {
        Box::new(Visitor {
            inspection: self,
            holder,
        })
    }
}

struct Visitor<'a, 'h, I: ?Sized> {
    inspection: &'a I,
    holder: &'a mut RsProblemsHolder<'h>,
}

impl<I: CrateVersionInspection + ?Sized> CargoDependencyCrateVisitor for Visitor<'_, '_, I> {
    fn visit_dependency(&mut self, db: &RoverDb, dependency: DependencyCrate) {
        if dependency.is_foreign() {
            return;
        }

        let Ok(Some(crate_)) =
            <dyn CratesLocalIndexService>::get_instance(db).get_crate(&dependency.crate_name)
        else {
            return;
        };

        let Some(version_element) = dependency.properties.get("version") else {
            return;
        };
        self.inspection.handle_crate_version(
            db,
            &dependency,
            &crate_,
            version_element,
            self.holder,
        );
    }
}
