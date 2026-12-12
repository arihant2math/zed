//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/TomlSchema.kt
//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/jsonSchema/CargoTomlJsonSchemaProviderFactory.kt
//!
//! The bundled JSON schema of `Cargo.toml` and the mapping of TOML elements to its nodes, the
//! base of the schema-driven completion and validation of manifests.

use std::fmt;
use std::sync::LazyLock;

use bitflags::bitflags;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::{
    TomlArray, TomlArrayTable, TomlFile, TomlHeaderOwner, TomlInlineTable, TomlKey, TomlKeyValue,
    TomlLiteral, TomlLiteralKind, TomlTable, TomlTableHeader, TomlValue,
};
use serde_json::Value;

/// The JSON schema of `Cargo.toml`.
const CARGO_TOML_SCHEMA_JSON: &str = include_str!("cargo.toml-schema.json");

static CARGO_TOML_SCHEMA: LazyLock<CargoTomlSchema> = LazyLock::new(|| {
    let root = serde_json::from_str(CARGO_TOML_SCHEMA_JSON)
        .expect("invariant: the bundled Cargo.toml schema is valid JSON");
    CargoTomlSchema { root }
});

/// The schema that accepts anything, `true` in JSON schema.
static ANY_SCHEMA: Value = Value::Bool(true);

/// How deep `$ref`s and `anyOf`s are followed, a guard against cyclic schemas.
const MAX_SCHEMA_DEPTH: usize = 16;

/// A parsed JSON schema of TOML documents.
#[derive(Debug, Clone, PartialEq)]
pub struct CargoTomlSchema {
    root: Value,
}

impl CargoTomlSchema {
    /// The bundled schema of `Cargo.toml`.
    pub fn get() -> &'static CargoTomlSchema {
        &CARGO_TOML_SCHEMA
    }

    pub fn root(&self) -> SchemaNode<'_> {
        SchemaNode {
            value: &self.root,
            root: &self.root,
        }
    }

    /// The schema nodes describing the element at `path`; empty if the path leaves the
    /// schema, e.g. at an unknown key.
    pub fn nodes_at(&self, path: &[TomlPathSegment]) -> Vec<SchemaNode<'_>> {
        nodes_at(vec![self.root()], path)
    }
}

/// The schema nodes reached from `nodes` by following `path`.
pub fn nodes_at<'a>(nodes: Vec<SchemaNode<'a>>, path: &[TomlPathSegment]) -> Vec<SchemaNode<'a>> {
    path.iter()
        .fold(nodes, |nodes, segment| step(&nodes, segment))
}

/// The schema nodes of the child `segment` of the elements described by `nodes`.
///
/// A key applied to an array of tables refers to the last table of the array, as the keys of
/// `[bin.foo]` after `[[bin]]` do.
pub fn step<'a>(nodes: &[SchemaNode<'a>], segment: &TomlPathSegment) -> Vec<SchemaNode<'a>> {
    let mut result = Vec::new();
    for node in nodes {
        match segment {
            TomlPathSegment::Key(key) => {
                result.extend(node.property(key));
                if !node.accepts(SchemaTypes::OBJECT) {
                    for item in node.items() {
                        result.extend(item.property(key));
                    }
                }
            }
            TomlPathSegment::Item => result.extend(node.items()),
        }
    }
    result
}

/// A step of the path from the root of a TOML document to one of its elements.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum TomlPathSegment {
    Key(String),
    /// An element of an array, or a table of an array of tables.
    Item,
}

impl TomlPathSegment {
    pub fn key(&self) -> Option<&str> {
        match self {
            TomlPathSegment::Key(key) => Some(key),
            TomlPathSegment::Item => None,
        }
    }
}

bitflags! {
    /// The JSON schema types of a node.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct SchemaTypes: u8 {
        const STRING = 1;
        const INTEGER = 1 << 1;
        const NUMBER = 1 << 2;
        const BOOLEAN = 1 << 3;
        const ARRAY = 1 << 4;
        const OBJECT = 1 << 5;
    }
}

impl SchemaTypes {
    fn of_type_name(name: &str) -> SchemaTypes {
        match name {
            "string" => SchemaTypes::STRING,
            "integer" => SchemaTypes::INTEGER,
            "number" => SchemaTypes::NUMBER | SchemaTypes::INTEGER,
            "boolean" => SchemaTypes::BOOLEAN,
            "array" => SchemaTypes::ARRAY,
            "object" => SchemaTypes::OBJECT,
            _ => SchemaTypes::empty(),
        }
    }

    pub fn of_json_value(value: &Value) -> SchemaTypes {
        match value {
            Value::String(_) => SchemaTypes::STRING,
            Value::Number(number) if number.is_f64() => SchemaTypes::NUMBER,
            Value::Number(_) => SchemaTypes::INTEGER,
            Value::Bool(_) => SchemaTypes::BOOLEAN,
            Value::Array(_) => SchemaTypes::ARRAY,
            Value::Object(_) => SchemaTypes::OBJECT,
            Value::Null => SchemaTypes::empty(),
        }
    }
}

impl fmt::Display for SchemaTypes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut names = Vec::new();
        let types = if self.contains(SchemaTypes::NUMBER) {
            names.push("number");
            self.difference(SchemaTypes::NUMBER | SchemaTypes::INTEGER)
        } else {
            *self
        };
        for (flag, name) in [
            (SchemaTypes::STRING, "string"),
            (SchemaTypes::INTEGER, "integer"),
            (SchemaTypes::BOOLEAN, "boolean"),
            (SchemaTypes::ARRAY, "array"),
            (SchemaTypes::OBJECT, "table"),
        ] {
            if types.contains(flag) {
                names.push(name);
            }
        }
        f.write_str(&names.join(" or "))
    }
}

/// A node of a JSON schema together with the root its `$ref`s are resolved against.
#[derive(Debug, Clone, Copy)]
pub struct SchemaNode<'a> {
    value: &'a Value,
    root: &'a Value,
}

impl<'a> SchemaNode<'a> {
    fn with(self, value: &'a Value) -> SchemaNode<'a> {
        SchemaNode {
            value,
            root: self.root,
        }
    }

    fn get(self, key: &str) -> Option<&'a Value> {
        self.value.as_object()?.get(key)
    }

    /// The node `$ref` points to, transitively.
    fn resolved(self) -> SchemaNode<'a> {
        let mut node = self;
        for _ in 0..MAX_SCHEMA_DEPTH {
            let Some(target) = node.get("$ref").and_then(Value::as_str) else {
                return node;
            };
            let Some(target) = target
                .strip_prefix('#')
                .and_then(|pointer| node.root.pointer(pointer))
            else {
                tracing::error!("unresolved reference `{target}` in a JSON schema");
                return node.with(&ANY_SCHEMA);
            };
            node = node.with(target);
        }
        node
    }

    /// The alternatives of `anyOf` and `oneOf`, flattened and resolved; the node itself if it
    /// has none.
    pub fn variants(self) -> Vec<SchemaNode<'a>> {
        let mut result = Vec::new();
        self.collect_variants(&mut result, 0);
        result
    }

    fn collect_variants(self, result: &mut Vec<SchemaNode<'a>>, depth: usize) {
        let node = self.resolved();
        let alternatives = node
            .get("anyOf")
            .or_else(|| node.get("oneOf"))
            .and_then(Value::as_array);
        match alternatives {
            Some(alternatives) if depth < MAX_SCHEMA_DEPTH => {
                for alternative in alternatives {
                    node.with(alternative).collect_variants(result, depth + 1);
                }
            }
            _ => result.push(node),
        }
    }

    /// Whether the node accepts anything: `true`, or a schema without any constraint.
    pub fn is_any(self) -> bool {
        self.variants()
            .into_iter()
            .any(|variant| match variant.value {
                Value::Bool(value) => *value,
                Value::Object(object) => ![
                    "type",
                    "enum",
                    "properties",
                    "additionalProperties",
                    "items",
                ]
                .iter()
                .any(|key| object.contains_key(*key)),
                _ => false,
            })
    }

    /// The types of the values the node accepts; all types if it accepts anything.
    pub fn types(self) -> SchemaTypes {
        if self.is_any() {
            return SchemaTypes::all();
        }
        self.variants()
            .into_iter()
            .map(SchemaNode::own_types)
            .fold(SchemaTypes::empty(), SchemaTypes::union)
    }

    fn own_types(self) -> SchemaTypes {
        match self.get("type") {
            Some(Value::String(name)) => SchemaTypes::of_type_name(name),
            Some(Value::Array(names)) => names
                .iter()
                .filter_map(Value::as_str)
                .map(SchemaTypes::of_type_name)
                .fold(SchemaTypes::empty(), SchemaTypes::union),
            _ => {
                if let Some(values) = self.get("enum").and_then(Value::as_array) {
                    values
                        .iter()
                        .map(SchemaTypes::of_json_value)
                        .fold(SchemaTypes::empty(), SchemaTypes::union)
                } else if self.get("properties").is_some()
                    || self.get("additionalProperties").is_some()
                {
                    SchemaTypes::OBJECT
                } else if self.get("items").is_some() {
                    SchemaTypes::ARRAY
                } else {
                    SchemaTypes::all()
                }
            }
        }
    }

    /// Whether the node accepts values of any of `types`.
    pub fn accepts(self, types: SchemaTypes) -> bool {
        self.types().intersects(types)
    }

    /// Whether the node can be written as an array of tables, `[[name]]`.
    pub fn accepts_array_of_tables(self) -> bool {
        if self.is_any() {
            return true;
        }
        self.variants().into_iter().any(|variant| {
            variant.own_types().contains(SchemaTypes::ARRAY)
                && variant
                    .own_items()
                    .is_none_or(|items| items.accepts(SchemaTypes::OBJECT))
        })
    }

    /// Whether the node can only be written as an array of tables: it accepts arrays of tables
    /// but no tables.
    pub fn is_array_of_tables(self) -> bool {
        !self.is_any()
            && !self.accepts(SchemaTypes::OBJECT)
            && self.variants().into_iter().any(|variant| {
                variant.own_types().contains(SchemaTypes::ARRAY)
                    && variant
                        .own_items()
                        .is_some_and(|items| items.accepts(SchemaTypes::OBJECT))
            })
    }

    fn own_items(self) -> Option<SchemaNode<'a>> {
        self.get("items").map(|items| self.with(items))
    }

    /// The schema of the elements of arrays the node accepts.
    pub fn items(self) -> Vec<SchemaNode<'a>> {
        if self.is_any() {
            return vec![self.with(&ANY_SCHEMA)];
        }
        self.variants()
            .into_iter()
            .filter(|variant| variant.own_types().contains(SchemaTypes::ARRAY))
            .map(|variant| variant.own_items().unwrap_or(variant.with(&ANY_SCHEMA)))
            .collect()
    }

    /// The schema of the value of `key` in tables the node accepts; empty if no such table
    /// can have the key.
    pub fn property(self, key: &str) -> Vec<SchemaNode<'a>> {
        if self.is_any() {
            return vec![self.with(&ANY_SCHEMA)];
        }
        let mut result = Vec::new();
        for variant in self.variants() {
            if !variant.own_types().contains(SchemaTypes::OBJECT) {
                continue;
            }
            if let Some(property) = variant
                .get("properties")
                .and_then(|properties| properties.get(key))
            {
                result.push(variant.with(property));
                continue;
            }
            match variant.get("additionalProperties") {
                Some(Value::Bool(false)) => {}
                Some(additional) => result.push(variant.with(additional)),
                None => result.push(variant.with(&ANY_SCHEMA)),
            }
        }
        result
    }

    /// The keys declared by the tables the node accepts, in the order of the schema.
    pub fn properties(self) -> Vec<(&'a str, SchemaNode<'a>)> {
        let mut result: Vec<(&'a str, SchemaNode<'a>)> = Vec::new();
        for variant in self.variants() {
            let Some(properties) = variant.get("properties").and_then(Value::as_object) else {
                continue;
            };
            for (name, property) in properties {
                if result.iter().all(|(it, _)| it != name) {
                    result.push((name.as_str(), variant.with(property)));
                }
            }
        }
        result
    }

    /// Whether tables of this node only allow the keys it declares.
    pub fn forbids_unknown_keys(self) -> bool {
        if self.is_any() {
            return false;
        }
        let objects: Vec<SchemaNode<'a>> = self
            .variants()
            .into_iter()
            .filter(|variant| variant.own_types().contains(SchemaTypes::OBJECT))
            .collect();
        !objects.is_empty()
            && objects
                .iter()
                .all(|variant| variant.get("additionalProperties") == Some(&Value::Bool(false)))
    }

    /// The values the node is restricted to, of all its variants with an `enum`.
    pub fn enum_values(self) -> Vec<&'a Value> {
        self.variants()
            .into_iter()
            .filter_map(|variant| variant.get("enum").and_then(Value::as_array))
            .flatten()
            .collect()
    }

    /// Whether a scalar value of `types` matching `value` is accepted by a variant.
    pub fn accepts_scalar(self, types: SchemaTypes, value: &Value) -> bool {
        if self.is_any() {
            return true;
        }
        self.variants().into_iter().any(|variant| {
            variant.own_types().intersects(types)
                && variant
                    .get("enum")
                    .and_then(Value::as_array)
                    .is_none_or(|values| values.iter().any(|it| json_eq(it, value)))
        })
    }

    pub fn description(self) -> Option<&'a str> {
        self.get("description")
            .or_else(|| self.resolved().get("description"))
            .and_then(Value::as_str)
    }

    pub fn is_deprecated(self) -> bool {
        [self, self.resolved()]
            .iter()
            .any(|node| node.get("deprecated") == Some(&Value::Bool(true)))
    }

    /// Whether the value can be inherited from the workspace with `workspace = true`.
    pub fn is_workspace_inheritable(self) -> bool {
        self.variants().into_iter().any(|variant| {
            variant.own_types() == SchemaTypes::OBJECT
                && variant.forbids_unknown_keys()
                && variant
                    .properties()
                    .iter()
                    .map(|(name, _)| *name)
                    .eq(["workspace"])
        })
    }
}

fn json_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a.as_f64() == b.as_f64(),
        _ => a == b,
    }
}

/// The schema type of a TOML value with the JSON value of a scalar.
#[derive(Debug, Clone, PartialEq)]
pub struct TomlValueType {
    pub types: SchemaTypes,
    /// The value of a literal; `None` for arrays, tables and unparsable literals.
    pub value: Option<Value>,
}

impl TomlValueType {
    pub fn of(value: &TomlValue) -> Option<TomlValueType> {
        match value {
            TomlValue::Literal(literal) => TomlValueType::of_literal(literal),
            TomlValue::Array(_) => Some(TomlValueType {
                types: SchemaTypes::ARRAY,
                value: None,
            }),
            TomlValue::InlineTable(_) => Some(TomlValueType {
                types: SchemaTypes::OBJECT,
                value: None,
            }),
        }
    }

    pub fn of_literal(literal: &TomlLiteral) -> Option<TomlValueType> {
        Some(match literal.kind()? {
            TomlLiteralKind::Boolean(boolean) => TomlValueType {
                types: SchemaTypes::BOOLEAN,
                value: Some(Value::Bool(boolean.value())),
            },
            TomlLiteralKind::Number(number) if number.is_float() => TomlValueType {
                types: SchemaTypes::NUMBER,
                value: number
                    .as_f64()
                    .and_then(serde_json::Number::from_f64)
                    .map(Value::Number),
            },
            TomlLiteralKind::Number(number) => TomlValueType {
                types: SchemaTypes::INTEGER,
                value: number.as_i64().map(Value::from),
            },
            TomlLiteralKind::String(string) => TomlValueType {
                types: SchemaTypes::STRING,
                value: string.value().map(Value::String),
            },
            TomlLiteralKind::DateTime(_) => TomlValueType {
                types: SchemaTypes::STRING,
                value: None,
            },
        })
    }

    /// The name of the type in problem descriptions.
    pub fn name(&self) -> String {
        self.types.to_string()
    }
}

/// The segments of a key with quotes removed.
pub fn key_segments(key: &TomlKey) -> Option<Vec<TomlPathSegment>> {
    key.segments()
        .map(|segment| segment.name().map(TomlPathSegment::Key))
        .collect()
}

/// The path of the table introduced by `header`, `[a.b]` or `[[a.b]]`.
pub fn header_path(header: &TomlTableHeader) -> Option<Vec<TomlPathSegment>> {
    key_segments(&header.key()?)
}

/// The path of the values of the entries of a table-like node: the file, a table, a table of
/// an array of tables or an inline table.
pub fn entries_owner_path(owner: &SyntaxNode) -> Option<Vec<TomlPathSegment>> {
    if TomlFile::can_cast(owner.kind()) {
        Some(Vec::new())
    } else if let Some(table) = TomlTable::cast(owner.clone()) {
        header_path(&table.header()?)
    } else if let Some(table) = TomlArrayTable::cast(owner.clone()) {
        let mut path = header_path(&table.header()?)?;
        path.push(TomlPathSegment::Item);
        Some(path)
    } else if TomlInlineTable::can_cast(owner.kind()) {
        value_path(owner)
    } else {
        None
    }
}

/// The path of the value of `key_value`, the path of its owner followed by its key.
pub fn key_value_path(key_value: &TomlKeyValue) -> Option<Vec<TomlPathSegment>> {
    let mut path = entries_owner_path(&key_value.syntax().parent()?)?;
    path.extend(key_segments(&key_value.key()?)?);
    Some(path)
}

/// The path of a value node: the value of a key-value or an element of an array.
pub fn value_path(value: &SyntaxNode) -> Option<Vec<TomlPathSegment>> {
    let parent = value.parent()?;
    if let Some(key_value) = TomlKeyValue::cast(parent.clone()) {
        key_value_path(&key_value)
    } else if TomlArray::can_cast(parent.kind()) {
        let mut path = value_path(&parent)?;
        path.push(TomlPathSegment::Item);
        Some(path)
    } else {
        None
    }
}

/// The path of `segments` as plain keys, `None` if it contains array items.
pub fn path_keys(path: &[TomlPathSegment]) -> Option<Vec<&str>> {
    path.iter().map(TomlPathSegment::key).collect()
}

#[cfg(test)]
mod tests {
    use rover_syntax::toml_syntax::TomlPsiFactory;

    use super::*;

    fn key(name: &str) -> TomlPathSegment {
        TomlPathSegment::Key(name.to_owned())
    }

    #[test]
    fn navigates_tables_and_arrays_of_tables() {
        let schema = CargoTomlSchema::get();
        let package = schema.nodes_at(&[key("package")]);
        assert!(package.iter().all(|it| it.accepts(SchemaTypes::OBJECT)));
        assert!(!package.iter().any(|it| it.accepts_array_of_tables()));

        let bin = schema.nodes_at(&[key("bin")]);
        assert!(bin.iter().all(|it| it.is_array_of_tables()));
        let bin_name = schema.nodes_at(&[key("bin"), TomlPathSegment::Item, key("name")]);
        assert!(bin_name.iter().all(|it| it.types() == SchemaTypes::STRING));

        let features = schema.nodes_at(&[key("features")]);
        assert!(!features.iter().any(|it| it.accepts_array_of_tables()));
        let keywords = schema.nodes_at(&[key("package"), key("keywords")]);
        assert!(!keywords.iter().any(|it| it.accepts_array_of_tables()));

        assert!(
            schema
                .nodes_at(&[key("package"), key("unknown")])
                .is_empty()
        );
        assert!(
            !schema
                .nodes_at(&[key("package"), key("metadata"), key("x")])
                .is_empty()
        );
    }

    #[test]
    fn workspace_inheritance() {
        let schema = CargoTomlSchema::get();
        let version = schema.nodes_at(&[key("package"), key("version")]);
        assert!(version.iter().all(|it| it.is_workspace_inheritable()));
        let name = schema.nodes_at(&[key("package"), key("name")]);
        assert!(!name.iter().any(|it| it.is_workspace_inheritable()));
        let lints_workspace = schema.nodes_at(&[key("lints"), key("workspace")]);
        assert!(
            lints_workspace
                .iter()
                .all(|it| it.accepts_scalar(SchemaTypes::BOOLEAN, &Value::Bool(true)))
        );
        let dependency_workspace =
            schema.nodes_at(&[key("dependencies"), key("serde"), key("workspace")]);
        assert!(
            dependency_workspace
                .iter()
                .any(|it| it.accepts_scalar(SchemaTypes::BOOLEAN, &Value::Bool(true)))
        );
    }

    #[test]
    fn enums_of_resolver_and_edition() {
        let schema = CargoTomlSchema::get();
        let resolver = schema.nodes_at(&[key("workspace"), key("resolver")]);
        let values: Vec<&Value> = resolver.iter().flat_map(|it| it.enum_values()).collect();
        assert_eq!(values, ["1", "2", "3"]);
        let edition = schema.nodes_at(&[key("package"), key("edition")]);
        assert!(
            edition
                .iter()
                .any(|it| it.accepts_scalar(SchemaTypes::STRING, &Value::from("2024")))
        );
        assert!(
            !edition
                .iter()
                .any(|it| it.accepts_scalar(SchemaTypes::STRING, &Value::from("2027")))
        );
    }

    #[test]
    fn paths_of_elements() {
        let file = TomlPsiFactory::create_file(
            "[[bin]]\nname = \"a\"\n[dependencies]\nfoo = { version = \"1\", features = [\"x\"] }\n",
        );
        let paths: Vec<Vec<TomlPathSegment>> = file
            .syntax()
            .descendants()
            .filter_map(TomlKeyValue::cast)
            .filter_map(|it| key_value_path(&it))
            .collect();
        assert_eq!(
            paths,
            [
                vec![key("bin"), TomlPathSegment::Item, key("name")],
                vec![key("dependencies"), key("foo")],
                vec![key("dependencies"), key("foo"), key("version")],
                vec![key("dependencies"), key("foo"), key("features")],
            ]
        );
    }
}
