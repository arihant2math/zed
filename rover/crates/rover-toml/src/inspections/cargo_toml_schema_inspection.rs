//! Validates `Cargo.toml` against the bundled JSON schema of Cargo manifests: unknown keys,
//! values of incompatible types or outside of the allowed values, and tables declared with
//! the wrong kind of header.

use rover_base::bundle::{RsBundle, RsTomlBundle};
use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_ide::framework::annotator::{
    HighlightSeverity, LocalInspection, ProblemDescriptor, ProblemHighlightType, RsProblemsHolder,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{
    TomlArrayTable, TomlHeaderOwner, TomlKey, TomlKeySegment, TomlKeyValue, TomlTable,
    TomlTableHeader, TomlValue,
};
use serde_json::Value;

use crate::inspections::cargo_toml_inspection_tool_base::CargoTomlInspectionToolBase;
use crate::inspections::cargo_toml_invalid_value_inspection::checks_value_of;
use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};
use crate::json_schema::cargo_toml_schema::{
    CargoTomlSchema, SchemaNode, SchemaTypes, TomlPathSegment, TomlValueType, entries_owner_path,
    step,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlSchemaInspection;

impl LocalInspection for CargoTomlSchemaInspection {
    fn short_name(&self) -> &'static str {
        "CargoTomlSchema"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.cargo.toml.schema.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for CargoTomlSchemaInspection {
    fn build_visitor_internal<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        self.build_cargo_toml_visitor_internal(db, holder, is_on_the_fly)
    }
}

impl CargoTomlInspectionToolBase for CargoTomlSchemaInspection {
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

impl Visitor<'_, '_> {
    fn register(&mut self, range: TextRange, message: String, highlight: ProblemHighlightType) {
        self.holder.holder.register_problem(ProblemDescriptor::new(
            range,
            message,
            highlight,
            Vec::new(),
        ));
    }

    fn unknown_key(&mut self, segment: &TomlKeySegment, name: &str) {
        self.register(
            segment.syntax().text_range(),
            RsTomlBundle::message("cargo.toml.schema.unknown.key", &[&name]),
            ProblemHighlightType::Warning,
        );
    }

    fn incompatible_type(&mut self, range: TextRange, expected: &[SchemaNode<'_>], found: &str) {
        let expected = expected
            .iter()
            .map(|node| node.types())
            .fold(SchemaTypes::empty(), SchemaTypes::union);
        self.register(
            range,
            RsTomlBundle::message(
                "cargo.toml.schema.incompatible.type",
                &[&expected.to_string(), &found],
            ),
            ProblemHighlightType::GenericErrorOrWarning,
        );
    }

    /// Follows the segments of `key` from `nodes`, reporting unknown keys and segments that
    /// must be tables. `None` if the key leaves the schema.
    fn walk_key<'s>(
        &mut self,
        mut nodes: Vec<SchemaNode<'s>>,
        key: &TomlKey,
    ) -> Option<Vec<SchemaNode<'s>>> {
        let mut previous: Option<TomlKeySegment> = None;
        for segment in key.segments() {
            if let Some(previous) = &previous
                && !nodes
                    .iter()
                    .any(|node| node.accepts(SchemaTypes::OBJECT) || node.is_array_of_tables())
            {
                self.incompatible_type(previous.syntax().text_range(), &nodes, "table");
                return None;
            }
            let name = segment.name()?;
            let next = step(&nodes, &TomlPathSegment::Key(name.clone()));
            if next.is_empty() {
                if nodes.iter().all(|node| node.forbids_unknown_keys()) {
                    self.unknown_key(&segment, &name);
                }
                return None;
            }
            nodes = next;
            previous = Some(segment);
        }
        Some(nodes)
    }

    fn header_nodes<'s>(
        &mut self,
        schema: &'s CargoTomlSchema,
        header: &TomlTableHeader,
    ) -> Option<(TomlKey, Vec<SchemaNode<'s>>)> {
        let key = header.key()?;
        let nodes = self.walk_key(vec![schema.root()], &key)?;
        if nodes.iter().any(|node| node.is_any()) {
            return None;
        }
        Some((key, nodes))
    }

    /// Checks `value` against `nodes`; `name` is the key the value belongs to.
    fn check_value(&mut self, nodes: &[SchemaNode<'_>], value: &TomlValue, name: &str) {
        if nodes.is_empty() || nodes.iter().any(|node| node.is_any()) {
            return;
        }
        let Some(value_type) = TomlValueType::of(value) else {
            return;
        };
        let range = value.syntax().text_range();
        if !nodes.iter().any(|node| node.accepts(value_type.types)) {
            self.incompatible_type(range, nodes, &value_type.name());
            return;
        }
        match value {
            TomlValue::Literal(_) => {
                let Some(json) = &value_type.value else {
                    return;
                };
                if nodes
                    .iter()
                    .any(|node| node.accepts_scalar(value_type.types, json))
                {
                    return;
                }
                let expected = nodes
                    .iter()
                    .flat_map(|node| node.enum_values())
                    .filter(|it| SchemaTypes::of_json_value(it).intersects(value_type.types))
                    .map(Value::to_string)
                    .collect::<Vec<_>>()
                    .join(", ");
                self.register(
                    range,
                    RsTomlBundle::message("cargo.toml.unknown.value", &[&name, &expected]),
                    ProblemHighlightType::GenericErrorOrWarning,
                );
            }
            TomlValue::Array(array) => {
                let items: Vec<SchemaNode<'_>> =
                    nodes.iter().flat_map(|node| node.items()).collect();
                for element in array.elements() {
                    self.check_value(&items, &element, name);
                }
            }
            TomlValue::InlineTable(_) => {}
        }
    }
}

impl TomlVisitor for Visitor<'_, '_> {
    fn visit_table(&mut self, _db: &RoverDb, element: &TomlTable) {
        let schema = CargoTomlSchema::get();
        let Some(header) = element.header() else {
            return;
        };
        let Some((key, nodes)) = self.header_nodes(schema, &header) else {
            return;
        };
        if nodes.iter().any(|node| node.accepts(SchemaTypes::OBJECT)) {
            return;
        }
        let name = key.syntax().text();
        if nodes.iter().any(|node| node.is_array_of_tables()) {
            self.register(
                key.syntax().text_range(),
                RsTomlBundle::message("cargo.toml.schema.array.of.tables.expected", &[&name]),
                ProblemHighlightType::GenericErrorOrWarning,
            );
        } else {
            self.incompatible_type(key.syntax().text_range(), &nodes, "table");
        }
    }

    fn visit_array_table(&mut self, _db: &RoverDb, element: &TomlArrayTable) {
        let schema = CargoTomlSchema::get();
        let Some(header) = element.header() else {
            return;
        };
        let Some((key, nodes)) = self.header_nodes(schema, &header) else {
            return;
        };
        if nodes.iter().any(|node| node.accepts_array_of_tables()) {
            return;
        }
        self.register(
            key.syntax().text_range(),
            RsTomlBundle::message(
                "cargo.toml.schema.not.array.of.tables",
                &[&key.syntax().text()],
            ),
            ProblemHighlightType::GenericErrorOrWarning,
        );
    }

    fn visit_key_value(&mut self, _db: &RoverDb, element: &TomlKeyValue) {
        let schema = CargoTomlSchema::get();
        let Some(owner_path) = element
            .syntax()
            .parent()
            .and_then(|owner| entries_owner_path(&owner))
        else {
            return;
        };
        let owner = schema.nodes_at(&owner_path);
        if owner.is_empty() || owner.iter().any(|node| node.is_any()) {
            return;
        }
        let Some(key) = element.key() else {
            return;
        };
        let Some(nodes) = self.walk_key(owner, &key) else {
            return;
        };
        if checks_value_of(element) {
            return;
        }
        let Some(value) = element.value() else {
            return;
        };
        let name = key
            .segments()
            .last()
            .and_then(|segment| segment.name())
            .unwrap_or_default();
        self.check_value(&nodes, &value, &name);
    }
}
