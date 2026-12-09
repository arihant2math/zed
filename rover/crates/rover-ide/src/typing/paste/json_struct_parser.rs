//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/typing/paste/JsonStructParser.kt

use std::hash::{Hash, Hasher};

use indexmap::{IndexMap, IndexSet};
use rustc_hash::FxHasher;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DataType {
    Integer,
    Float,
    Boolean,
    String,
    Unknown,
    StructRef(Struct),
    Array(Box<DataType>),
    Nullable(Box<DataType>),
}

impl DataType {
    /// Returns the first non-nullable type contained in this type.
    pub fn unwrap(&self) -> &DataType {
        match self {
            DataType::Nullable(type_) => type_,
            _ => self,
        }
    }
}

/// A JSON object shape. Structs with the same field names and types are considered the same,
/// regardless of field order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Struct {
    pub fields: IndexMap<String, DataType>,
}

impl Struct {
    pub fn new(fields: IndexMap<String, DataType>) -> Struct {
        Struct { fields }
    }
}

impl Hash for Struct {
    fn hash<H: Hasher>(&self, state: &mut H) {
        let entries = self.fields.iter().fold(0u64, |sum, entry| {
            let mut hasher = FxHasher::default();
            entry.hash(&mut hasher);
            sum.wrapping_add(hasher.finish())
        });
        state.write_usize(self.fields.len());
        state.write_u64(entries);
    }
}

/// Tries to parse the input text as a JSON object.
///
/// Extracts a list of (unique) structs that were encountered in the JSON object, inner structs
/// first.
pub fn extract_structs_from_json(text: &str) -> Option<Vec<Struct>> {
    todo!()
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Field {
    pub name: String,
    pub type_: DataType,
}

impl Field {
    pub fn new(name: String, type_: DataType) -> Field {
        Field { name, type_ }
    }
}

/// A walk over a [`DataType`]. The `super_visit_*` methods continue the walk into the contained
/// types and are what overriding `visit_*` methods call to keep descending.
pub trait DataTypeVisitor {
    fn visit(&mut self, data_type: &DataType) {
        match data_type {
            DataType::Array(type_) => self.visit_array(type_),
            DataType::Nullable(type_) => self.visit_nullable(type_),
            DataType::StructRef(struct_) => self.visit_struct(struct_),
            DataType::Boolean => self.visit_boolean(),
            DataType::Float => self.visit_float(),
            DataType::Integer => self.visit_integer(),
            DataType::String => self.visit_string(),
            DataType::Unknown => self.visit_unknown(),
        }
    }

    /// Visits an array with elements of `type_`.
    fn visit_array(&mut self, type_: &DataType) {
        self.super_visit_array(type_);
    }

    /// Visits a nullable `type_`.
    fn visit_nullable(&mut self, type_: &DataType) {
        self.super_visit_nullable(type_);
    }

    fn visit_struct(&mut self, struct_: &Struct) {
        self.super_visit_struct(struct_);
    }

    fn visit_integer(&mut self) {}

    fn visit_float(&mut self) {}

    fn visit_boolean(&mut self) {}

    fn visit_string(&mut self) {}

    fn visit_unknown(&mut self) {}

    fn super_visit_array(&mut self, type_: &DataType) {
        self.visit(type_);
    }

    fn super_visit_nullable(&mut self, type_: &DataType) {
        self.visit(type_);
    }

    fn super_visit_struct(&mut self, struct_: &Struct) {
        for field_type in struct_.fields.values() {
            self.visit(field_type);
        }
    }
}

/// Finds all unique structs contained in the root struct, the root included.
pub fn gather_encountered_structs(root: &Struct) -> IndexSet<Struct> {
    todo!()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum JsonToken {
    StartObject,
    EndObject,
    StartArray,
    EndArray,
    FieldName,
    ValueString,
    ValueNumberInt,
    ValueNumberFloat,
    ValueTrue,
    ValueFalse,
    ValueNull,
}

/// Malformed JSON input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct JsonParseError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JsonScope {
    Object,
    Array,
}

/// A streaming JSON tokenizer that accepts trailing commas in objects and arrays.
struct JsonParser<'a> {
    input: &'a str,
    pos: usize,
    scopes: Vec<JsonScope>,
    current_token: Option<JsonToken>,
    current_name: Option<String>,
}

impl<'a> JsonParser<'a> {
    fn new(input: &'a str) -> JsonParser<'a> {
        JsonParser {
            input,
            pos: 0,
            scopes: Vec::new(),
            current_token: None,
            current_name: None,
        }
    }

    /// Advances to the next token, `None` at the end of the input.
    fn next_token(&mut self) -> Result<Option<JsonToken>, JsonParseError> {
        todo!()
    }

    fn current_token(&self) -> Option<JsonToken> {
        self.current_token
    }

    /// The name of the field the current token belongs to.
    fn current_name(&self) -> Option<&str> {
        self.current_name.as_deref()
    }
}

#[derive(Default)]
struct StructParser {
    struct_map: IndexSet<Struct>,
}

impl StructParser {
    fn parse_struct(
        &mut self,
        parser: &mut JsonParser<'_>,
    ) -> Result<Option<Struct>, JsonParseError> {
        todo!()
    }

    fn register_struct(&mut self, struct_: Struct) {
        self.struct_map.insert(struct_);
    }

    fn parse_field(
        &mut self,
        parser: &mut JsonParser<'_>,
    ) -> Result<Option<Field>, JsonParseError> {
        todo!()
    }

    fn parse_array(
        &mut self,
        parser: &mut JsonParser<'_>,
    ) -> Result<Option<DataType>, JsonParseError> {
        todo!()
    }

    fn extract_struct_type(type_: &DataType) -> Option<&Struct> {
        todo!()
    }

    /// Tries to unify multiple array types containing a similar value to a single array type.
    fn unify_array_types(types: IndexSet<DataType>) -> IndexSet<DataType> {
        todo!()
    }

    fn generate_contained_type(&mut self, contained_types: IndexSet<DataType>) -> DataType {
        todo!()
    }

    /// Looks through a list of structs and tries to unify them to a single struct type with
    /// optional fields.
    fn unify_structs(&mut self, struct_types: &[&Struct]) -> DataType {
        todo!()
    }

    fn parse_data_type(&mut self, parser: &mut JsonParser<'_>) -> Result<DataType, JsonParseError> {
        todo!()
    }
}
