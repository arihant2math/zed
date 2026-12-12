//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/TomlInvalidKeywordSegmentInspection.kt

use rover_base::bundle::RsBundle;
use rover_base::bundle::RsTomlBundle;
use rover_db::RoverDb;
use rover_ide::framework::annotator::{
    HighlightSeverity, LocalInspection, ProblemDescriptor, ProblemHighlightType, RsProblemsHolder,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::{SyntaxElement, SyntaxNode};
use rover_syntax::toml_syntax::{TomlKeyValue, TomlLiteralKind, TomlValue};

use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};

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
    fn visit_key_value(&mut self, _db: &RoverDb, element: &TomlKeyValue) {
        let Some(key) = element.key() else {
            return;
        };
        let mut segments = key.segments();
        let (Some(segment), None) = (segments.next(), segments.next()) else {
            return;
        };
        if segment.name().as_deref() != Some("keywords") {
            return;
        }
        let Some(TomlValue::Array(keywords_array)) = element.value() else {
            return;
        };
        let keywords: Vec<TomlValue> = keywords_array.elements().collect();
        if keywords.len() > 5 {
            self.register(
                keywords_array.syntax(),
                RsTomlBundle::message("rust.too.many.keywords", &[]),
            );
        }
        for keyword in &keywords {
            let TomlValue::Literal(literal) = keyword else {
                continue;
            };
            let Some(TomlLiteralKind::String(string)) = literal.kind() else {
                continue;
            };
            if string
                .value()
                .is_some_and(|value| !is_valid_keyword(&value))
            {
                self.register(
                    literal.syntax(),
                    RsTomlBundle::message("rust.invalid.keyword", &[]),
                );
            }
        }
    }
}

impl Visitor<'_, '_> {
    fn register(&mut self, element: &SyntaxNode, message: String) {
        self.holder.holder.register_problem(ProblemDescriptor::new(
            element.text_range(),
            message,
            ProblemHighlightType::GenericErrorOrWarning,
            Vec::new(),
        ));
    }
}

/// Whether `keyword` is accepted by crates.io: ASCII text starting with a letter, containing
/// only letters, numbers, `_` or `-`, with at most 20 characters.
fn is_valid_keyword(keyword: &str) -> bool {
    if keyword.is_empty() || keyword.encode_utf16().count() > 20 {
        return false;
    }
    if !keyword.starts_with(char::is_alphabetic) {
        return false;
    }
    keyword
        .chars()
        .all(|char| char.is_alphanumeric() || char == '_' || char == '-')
}
