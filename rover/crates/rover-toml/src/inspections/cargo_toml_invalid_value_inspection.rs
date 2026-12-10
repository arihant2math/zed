use rover_base::bundle::{RsBundle, RsTomlBundle};
use rover_db::RoverDb;
use rover_ide::framework::annotator::{
    HighlightSeverity, LocalInspection, ProblemDescriptor, ProblemHighlightType, RsProblemsHolder,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{
    TomlArrayTable, TomlFile, TomlHeaderOwner, TomlKey, TomlKeyValue, TomlLiteralKind, TomlTable,
    TomlTableHeader, TomlValue,
};

use crate::inspections::cargo_toml_inspection_tool_base::CargoTomlInspectionToolBase;
use crate::inspections::toml_local_inspection_tool_base::{
    TomlLocalInspectionToolBase, TomlVisitor,
};

/// The editions `cargo` accepts in `edition` keys.
pub const CARGO_EDITIONS: &[&str] = &["2015", "2018", "2021", "2024"];

/// The dependency resolver versions `cargo` accepts in `resolver` keys.
pub const CARGO_RESOLVERS: &[&str] = &["1", "2", "3"];

/// A key of `Cargo.toml` with a closed set of string values.
struct KnownValuesKey {
    name: &'static str,
    /// The tables the key can be in, as paths of their header segments.
    tables: &'static [&'static [&'static str]],
    values: &'static [&'static str],
}

const KNOWN_VALUES_KEYS: &[KnownValuesKey] = &[
    KnownValuesKey {
        name: "edition",
        tables: &[
            &["package"],
            &["workspace", "package"],
            &["lib"],
            &["bin"],
            &["example"],
            &["test"],
            &["bench"],
        ],
        values: CARGO_EDITIONS,
    },
    KnownValuesKey {
        name: "resolver",
        tables: &[&["package"], &["workspace"]],
        values: CARGO_RESOLVERS,
    },
];

/// Reports values of `edition` and `resolver` keys that `cargo` does not know.
#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlInvalidValueInspection;

impl LocalInspection for CargoTomlInvalidValueInspection {
    fn short_name(&self) -> &'static str {
        "CargoTomlInvalidValue"
    }

    fn display_name(&self) -> String {
        RsBundle::message("inspection.cargo.toml.invalid.value.display.name", &[])
    }

    fn default_severity(&self) -> HighlightSeverity {
        HighlightSeverity::Error
    }

    fn visit(&self, db: &RoverDb, element: &SyntaxElement, holder: &mut RsProblemsHolder<'_>) {
        self.inspect_element(db, element, holder);
    }
}

impl TomlLocalInspectionToolBase for CargoTomlInvalidValueInspection {
    fn build_visitor_internal<'a>(
        &'a self,
        db: &RoverDb,
        holder: &'a mut RsProblemsHolder<'_>,
        is_on_the_fly: bool,
    ) -> Option<Box<dyn TomlVisitor + 'a>> {
        self.build_cargo_toml_visitor_internal(db, holder, is_on_the_fly)
    }
}

impl CargoTomlInspectionToolBase for CargoTomlInvalidValueInspection {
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
    fn visit_key_value(&mut self, _db: &RoverDb, element: &TomlKeyValue) {
        let Some(TomlValue::Literal(literal)) = element.value() else {
            return;
        };
        let Some(key) = known_values_key(element) else {
            return;
        };
        let value = match literal.kind() {
            Some(TomlLiteralKind::String(string)) => string.value(),
            _ => None,
        };
        if value.is_some_and(|value| key.values.contains(&value.as_str())) {
            return;
        }
        let expected = key
            .values
            .iter()
            .map(|it| format!("\"{it}\""))
            .collect::<Vec<_>>()
            .join(", ");
        self.holder.holder.register_problem(ProblemDescriptor::new(
            literal.syntax().text_range(),
            RsTomlBundle::message("cargo.toml.unknown.value", &[&key.name, &expected]),
            ProblemHighlightType::GenericErrorOrWarning,
            Vec::new(),
        ));
    }
}

/// The key with known values `key_value` defines.
fn known_values_key(key_value: &TomlKeyValue) -> Option<&'static KnownValuesKey> {
    let path = key_value_path(key_value)?;
    let (name, table) = path.split_last()?;
    KNOWN_VALUES_KEYS
        .iter()
        .find(|key| key.name == name && key.tables.iter().any(|it| it.iter().eq(table.iter())))
}

/// Whether the literal value of `key_value` is checked by [`CargoTomlInvalidValueInspection`].
pub(crate) fn checks_value_of(key_value: &TomlKeyValue) -> bool {
    matches!(key_value.value(), Some(TomlValue::Literal(_)))
        && known_values_key(key_value).is_some()
}

/// The full dotted path of the key of `key_value`: the segments of the header of its table
/// followed by its own segments. `None` inside inline tables and arrays.
fn key_value_path(key_value: &TomlKeyValue) -> Option<Vec<String>> {
    let parent = key_value.syntax().parent()?;
    let header = if let Some(table) = TomlTable::cast(parent.clone()) {
        Some(table.header()?)
    } else if let Some(table) = TomlArrayTable::cast(parent.clone()) {
        Some(table.header()?)
    } else if TomlFile::can_cast(parent.kind()) {
        None
    } else {
        return None;
    };
    let mut path = header
        .as_ref()
        .and_then(TomlTableHeader::key)
        .map(|key| segment_names(&key))
        .unwrap_or_default();
    path.extend(segment_names(&key_value.key()?));
    Some(path)
}

fn segment_names(key: &TomlKey) -> Vec<String> {
    key.segments().filter_map(|it| it.name()).collect()
}
