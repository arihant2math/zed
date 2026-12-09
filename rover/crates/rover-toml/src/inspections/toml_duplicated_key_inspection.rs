//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/TomlDuplicatedKeyInspection.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_ide::framework::annotator::{HighlightSeverity, LocalInspection, RsProblemsHolder};
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{AnyTomlKeyValueOwner, TomlFile, TomlKeyValue};

use crate::inspections::toml_local_inspection_tool_base::{TomlLocalInspectionToolBase, TomlVisitor};

/// Reports keys defined more than once in the same table.
#[derive(Debug, Clone, Copy, Default)]
pub struct TomlDuplicatedKeyInspection;

impl LocalInspection for TomlDuplicatedKeyInspection {
    fn short_name(&self) -> &'static str {
        "TomlDuplicatedKey"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.duplicated.key.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for TomlDuplicatedKeyInspection {
    fn build_visitor_internal<'a>(
        &'a self,
        _db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        _is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        Some(Box::new(Visitor { holder }))
    }
}

struct Visitor<'a, 'h> {
    holder: &'a mut RsProblemsHolder<'h>,
}

impl Visitor<'_, '_> {
    /// Reports the keys of all `entries` whose dotted names occur more than once.
    fn highlight_duplicates(&mut self, db: &RoverDb, entries: &[TomlKeyValue]) {
        todo!()
    }
}

impl TomlVisitor for Visitor<'_, '_> {
    fn visit_key_value_owner(&mut self, db: &RoverDb, element: &AnyTomlKeyValueOwner) {
        todo!()
    }

    /// Top-level key-values have no key-value owner.
    fn visit_file(&mut self, db: &RoverDb, file: &TomlFile) {
        todo!()
    }
}
