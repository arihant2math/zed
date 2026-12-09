//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/TomlInvalidKeywordSegmentInspection.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_ide::framework::annotator::{HighlightSeverity, LocalInspection, RsProblemsHolder};
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::TomlKeyValue;

use crate::inspections::toml_local_inspection_tool_base::{TomlLocalInspectionToolBase, TomlVisitor};

/// Checks the `keywords` of a package: at most 5 keywords, each valid for crates.io.
#[derive(Debug, Clone, Copy, Default)]
pub struct TomlInvalidKeywordSegmentInspection;

impl LocalInspection for TomlInvalidKeywordSegmentInspection {
    fn short_name(&self) -> &'static str {
        "TomlInvalidKeywordSegment"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.toml.invalid.keyword.segment.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for TomlInvalidKeywordSegmentInspection {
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

impl TomlVisitor for Visitor<'_, '_> {
    fn visit_key_value(&mut self, db: &RoverDb, element: &TomlKeyValue) {
        todo!()
    }
}

/// Whether `keyword` is accepted by crates.io: ASCII text starting with a letter, containing
/// only letters, numbers, `_` or `-`, with at most 20 characters.
fn is_valid_keyword(keyword: &str) -> bool {
    todo!()
}
