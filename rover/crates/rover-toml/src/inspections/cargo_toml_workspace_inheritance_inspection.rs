//! Reports `key.workspace = true` inheriting an item the manifest of the workspace root does
//! not define.

use rover_base::bundle::{RsBundle, RsTomlBundle};
use rover_db::RoverDb;
use rover_ide::framework::annotator::{
    HighlightSeverity, LocalInspection, ProblemDescriptor, ProblemHighlightType, RsProblemsHolder,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::TomlKeyValue;

use crate::inspections::cargo_toml_inspection_tool_base::CargoTomlInspectionToolBase;
use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};
use crate::toml::workspace_inheritance::{
    WorkspaceInheritance, find_manifest_entry, workspace_root_manifest,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlWorkspaceInheritanceInspection;

impl LocalInspection for CargoTomlWorkspaceInheritanceInspection {
    fn short_name(&self) -> &'static str {
        "CargoTomlWorkspaceInheritance"
    }

    fn display_name(&self) -> String {
        RsBundle::message(
            "inspection.cargo.toml.workspace.inheritance.display.name",
            &[],
        )
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for CargoTomlWorkspaceInheritanceInspection {
    fn build_visitor_internal<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        self.build_cargo_toml_visitor_internal(db, holder, is_on_the_fly)
    }
}

impl CargoTomlInspectionToolBase for CargoTomlWorkspaceInheritanceInspection {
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

impl TomlVisitor for Visitor<'_, '_> {
    fn visit_key_value(&mut self, db: &RoverDb, element: &TomlKeyValue) {
        let Some(inheritance) = WorkspaceInheritance::of_key_value(element) else {
            return;
        };
        if !inheritance.is_enabled() {
            return;
        }
        let Some(root) = element
            .syntax()
            .file_id()
            .and_then(|file_id| workspace_root_manifest(db, file_id))
        else {
            return;
        };
        let path = inheritance.item.root_path();
        if find_manifest_entry(&root, &path).is_some() {
            return;
        }
        self.holder.holder.register_problem(ProblemDescriptor::new(
            inheritance.workspace_key.syntax().text_range(),
            RsTomlBundle::message("cargo.toml.workspace.not.defined", &[&path.join(".")]),
            ProblemHighlightType::GenericErrorOrWarning,
            Vec::new(),
        ));
    }
}
