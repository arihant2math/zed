//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/CrateNotFoundInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_ide::framework::annotator::{LocalInspection, RsProblemsHolder};
use rover_syntax::red::SyntaxElement;

use crate::crates::local::CratesLocalIndexService;
use crate::inspections::cargo_dependency_crate_visitor::{
    CargoDependencyCrateVisitor, DependencyCrate,
};
use crate::inspections::cargo_toml_inspection_tool_base::CargoTomlInspectionToolBase;
use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};

/// Reports crates.io dependencies missing from the local crates index.
#[derive(Debug, Clone, Copy, Default)]
pub struct CrateNotFoundInspection;

impl LocalInspection for CrateNotFoundInspection {
    fn short_name(&self) -> &'static str {
        "CrateNotFound"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.crate.not.found.display.name", &[])
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for CrateNotFoundInspection {
    fn build_visitor_internal<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        self.build_cargo_toml_visitor_internal(db, holder, is_on_the_fly)
    }
}

impl CargoTomlInspectionToolBase for CrateNotFoundInspection {
    fn requires_local_crate_index(&self) -> bool {
        true
    }

    fn build_cargo_toml_visitor<'a>(
        &'a self,
        holder: &'a mut RsProblemsHolder<'_>,
    ) -> Box<dyn TomlVisitor + 'a> {
        Box::new(Visitor { holder })
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl CargoDependencyCrateVisitor for Visitor<'_, '_> {
    fn visit_dependency(&mut self, db: &RoverDb, dependency: DependencyCrate) {
        if dependency.is_foreign() {
            return;
        }

        let crate_name = &dependency.crate_name;
        let Ok(crate_) = <dyn CratesLocalIndexService>::get_instance(db).get_crate(crate_name)
        else {
            return;
        };

        if crate_.is_none() {
            self.holder.register_problem(
                db,
                &PsiNode::new(RsNode::from(dependency.crate_name_element.clone())),
                RsBundle::message("inspection.message.crate.not.found", &[crate_name]),
                Vec::new(),
            );
        }
    }
}
