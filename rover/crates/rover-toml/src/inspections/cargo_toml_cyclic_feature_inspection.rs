//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/CargoTomlCyclicFeatureInspection.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_ide::framework::annotator::{HighlightSeverity, LocalInspection, RsProblemsHolder};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{
    TomlArray, TomlHeaderOwner, TomlKeyValue, TomlLiteral, TomlLiteralKind, TomlTable,
};

use crate::inspections::cargo_toml_inspection_tool_base::CargoTomlInspectionToolBase;
use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};
use crate::toml::util::UtilTomlTableHeaderExt;

/// Reports a feature of `[features]` that lists itself among its dependencies.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlCyclicFeatureInspection;

impl LocalInspection for CargoTomlCyclicFeatureInspection {
    fn short_name(&self) -> &'static str {
        "CargoTomlCyclicFeature"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.cargo.toml.cyclic.feature.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for CargoTomlCyclicFeatureInspection {
    fn build_visitor_internal<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        self.build_cargo_toml_visitor_internal(db, holder, is_on_the_fly)
    }
}

impl CargoTomlInspectionToolBase for CargoTomlCyclicFeatureInspection {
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
    fn visit_literal(&mut self, db: &RoverDb, element: &TomlLiteral) {
        let Some(parent_array) = element.syntax().parent().and_then(TomlArray::cast) else {
            return;
        };
        let Some(parent_key_value) = parent_array.syntax().parent().and_then(TomlKeyValue::cast)
        else {
            return;
        };
        let Some(parent_table) = parent_key_value.syntax().parent().and_then(TomlTable::cast)
        else {
            return;
        };
        if !parent_table
            .header()
            .is_some_and(|header| header.is_feature_list_header())
        {
            return;
        }

        let Some(parent_feature_name) = parent_key_value.key().map(|key| key.syntax().text())
        else {
            return;
        };
        let feature_name = match element.kind() {
            Some(TomlLiteralKind::String(string)) => string.value(),
            _ => None,
        };

        if feature_name.as_ref() == Some(&parent_feature_name) {
            self.holder.register_problem(
                db,
                &PsiNode::new(RsNode::from(element.syntax().clone())),
                RsBundle::message(
                    "inspection.message.cyclic.feature.dependency.feature.depends.on.itself",
                    &[&parent_feature_name],
                ),
                Vec::new(),
            );
        }
    }
}
