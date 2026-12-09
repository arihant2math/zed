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
    // Fast path to avoid creating a parser if the input does not look like a JSON object
    let input = text.trim();
    if !input.starts_with('{') || !input.ends_with('}') {
        return None;
    }

    let mut parser = JsonParser::new(input);
    let mut struct_parser = StructParser::default();

    // There must be an object at the root
    if parser.next_token().ok()? != Some(JsonToken::StartObject) {
        return None;
    }
    let root_struct = struct_parser.parse_struct(&mut parser).ok()??;

    // Return structs in reversed order to generate the inner structs first
    let mut structs: Vec<Struct> = gather_encountered_structs(&root_struct)
        .into_iter()
        .collect();
    structs.reverse();
    Some(structs)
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
    #[derive(Default)]
    struct Gatherer {
        structs: IndexSet<Struct>,
    }

    impl DataTypeVisitor for Gatherer {
        fn visit_struct(&mut self, struct_: &Struct) {
            self.structs.insert(struct_.clone());
            self.super_visit_struct(struct_);
        }
    }

    let mut gatherer = Gatherer::default();
    gatherer.visit(&DataType::StructRef(root.clone()));
    gatherer.structs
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

/// Maximum nesting of objects and arrays, matching the default limit of Jackson.
const MAX_NESTING_DEPTH: usize = 1000;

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
        let token = self.read_token()?;
        self.current_token = token;
        Ok(token)
    }

    fn read_token(&mut self) -> Result<Option<JsonToken>, JsonParseError> {
        if self.current_token == Some(JsonToken::FieldName) {
            self.skip_whitespace();
            self.expect(b':')?;
            self.skip_whitespace();
            return self.read_value().map(Some);
        }

        self.skip_whitespace();
        let Some(scope) = self.scopes.last().copied() else {
            return if self.peek().is_none() {
                Ok(None)
            } else {
                self.read_value().map(Some)
            };
        };

        let expect_comma = !matches!(
            self.current_token,
            Some(JsonToken::StartObject | JsonToken::StartArray)
        );
        let close = match scope {
            JsonScope::Object => b'}',
            JsonScope::Array => b']',
        };
        let mut c = self.peek().ok_or(JsonParseError)?;
        if expect_comma {
            if c != b',' && c != close {
                return Err(JsonParseError);
            }
            if c == b',' {
                self.pos += 1;
                self.skip_whitespace();
                c = self.peek().ok_or(JsonParseError)?;
            }
        }

        if c == close {
            self.pos += 1;
            self.scopes.pop();
            return Ok(Some(match scope {
                JsonScope::Object => JsonToken::EndObject,
                JsonScope::Array => JsonToken::EndArray,
            }));
        }

        match scope {
            JsonScope::Object => {
                if c != b'"' {
                    return Err(JsonParseError);
                }
                self.pos += 1;
                self.current_name = Some(self.read_string()?);
                Ok(Some(JsonToken::FieldName))
            }
            JsonScope::Array => self.read_value().map(Some),
        }
    }

    fn peek(&self) -> Option<u8> {
        self.input.as_bytes().get(self.pos).copied()
    }

    fn expect(&mut self, expected: u8) -> Result<(), JsonParseError> {
        if self.peek() != Some(expected) {
            return Err(JsonParseError);
        }
        self.pos += 1;
        Ok(())
    }

    fn skip_whitespace(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.pos += 1;
        }
    }

    fn read_value(&mut self) -> Result<JsonToken, JsonParseError> {
        match self.peek().ok_or(JsonParseError)? {
            b'{' => {
                self.push_scope(JsonScope::Object)?;
                Ok(JsonToken::StartObject)
            }
            b'[' => {
                self.push_scope(JsonScope::Array)?;
                Ok(JsonToken::StartArray)
            }
            b'"' => {
                self.pos += 1;
                self.read_string()?;
                Ok(JsonToken::ValueString)
            }
            b'-' | b'0'..=b'9' => self.read_number(),
            b't' => self.read_literal("true", JsonToken::ValueTrue),
            b'f' => self.read_literal("false", JsonToken::ValueFalse),
            b'n' => self.read_literal("null", JsonToken::ValueNull),
            _ => Err(JsonParseError),
        }
    }

    fn push_scope(&mut self, scope: JsonScope) -> Result<(), JsonParseError> {
        if self.scopes.len() >= MAX_NESTING_DEPTH {
            return Err(JsonParseError);
        }
        self.pos += 1;
        self.scopes.push(scope);
        Ok(())
    }

    fn read_literal(
        &mut self,
        literal: &str,
        token: JsonToken,
    ) -> Result<JsonToken, JsonParseError> {
        let rest = &self.input[self.pos..];
        if !rest.starts_with(literal) {
            return Err(JsonParseError);
        }
        let end = self.pos + literal.len();
        let is_identifier_part = |c: char| c.is_alphanumeric() || c == '_' || c == '$';
        if self.input[end..]
            .chars()
            .next()
            .is_some_and(is_identifier_part)
        {
            return Err(JsonParseError);
        }
        self.pos = end;
        Ok(token)
    }

    fn skip_digits(&mut self) -> usize {
        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_digit()) {
            self.pos += 1;
        }
        self.pos - start
    }

    fn read_number(&mut self) -> Result<JsonToken, JsonParseError> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => {
                self.pos += 1;
                if self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    return Err(JsonParseError);
                }
            }
            Some(b'1'..=b'9') => {
                self.skip_digits();
            }
            _ => return Err(JsonParseError),
        }

        let mut is_float = false;
        if self.peek() == Some(b'.') {
            is_float = true;
            self.pos += 1;
            if self.skip_digits() == 0 {
                return Err(JsonParseError);
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            is_float = true;
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if self.skip_digits() == 0 {
                return Err(JsonParseError);
            }
        }

        Ok(if is_float {
            JsonToken::ValueNumberFloat
        } else {
            JsonToken::ValueNumberInt
        })
    }

    /// Reads a string whose opening quote has already been consumed.
    fn read_string(&mut self) -> Result<String, JsonParseError> {
        let mut result = String::new();
        let mut run_start = self.pos;
        loop {
            let c = self.peek().ok_or(JsonParseError)?;
            match c {
                b'"' => {
                    result.push_str(&self.input[run_start..self.pos]);
                    self.pos += 1;
                    return Ok(result);
                }
                b'\\' => {
                    result.push_str(&self.input[run_start..self.pos]);
                    self.pos += 1;
                    result.push(self.read_escape()?);
                    run_start = self.pos;
                }
                0..=0x1f => return Err(JsonParseError),
                _ => self.pos += 1,
            }
        }
    }

    /// Reads the part of an escape sequence following the backslash.
    fn read_escape(&mut self) -> Result<char, JsonParseError> {
        let c = self.peek().ok_or(JsonParseError)?;
        self.pos += 1;
        Ok(match c {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{8}',
            b'f' => '\u{c}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let unit = self.read_hex4()?;
                match unit {
                    0xd800..=0xdbff if self.input[self.pos..].starts_with("\\u") => {
                        let saved = self.pos;
                        self.pos += 2;
                        let low = self.read_hex4()?;
                        if (0xdc00..=0xdfff).contains(&low) {
                            let code = 0x10000 + ((unit - 0xd800) << 10) + (low - 0xdc00);
                            char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER)
                        } else {
                            self.pos = saved;
                            char::REPLACEMENT_CHARACTER
                        }
                    }
                    _ => char::from_u32(unit).unwrap_or(char::REPLACEMENT_CHARACTER),
                }
            }
            _ => return Err(JsonParseError),
        })
    }

    fn read_hex4(&mut self) -> Result<u32, JsonParseError> {
        let digits = self
            .input
            .as_bytes()
            .get(self.pos..self.pos + 4)
            .ok_or(JsonParseError)?;
        let mut value = 0;
        for &digit in digits {
            value = value * 16 + (digit as char).to_digit(16).ok_or(JsonParseError)?;
        }
        self.pos += 4;
        Ok(value)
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
        if parser.current_token() != Some(JsonToken::StartObject) {
            return Ok(None);
        }

        let mut fields = IndexMap::new();
        while let Some(field) = self.parse_field(parser)? {
            // Ignore duplicate fields
            if fields.contains_key(&field.name) {
                continue;
            }
            fields.insert(field.name, field.type_);
        }

        if parser.current_token() != Some(JsonToken::EndObject) {
            return Ok(None);
        }

        let struct_ = Struct::new(fields);
        self.register_struct(struct_.clone());
        Ok(Some(struct_))
    }

    fn register_struct(&mut self, struct_: Struct) {
        self.struct_map.insert(struct_);
    }

    fn parse_field(
        &mut self,
        parser: &mut JsonParser<'_>,
    ) -> Result<Option<Field>, JsonParseError> {
        if parser.next_token()? != Some(JsonToken::FieldName) {
            return Ok(None);
        }

        let name = parser.current_name().unwrap_or_default().to_owned();
        let type_ = self.parse_data_type(parser)?;
        Ok(Some(Field::new(name, type_)))
    }

    fn parse_array(
        &mut self,
        parser: &mut JsonParser<'_>,
    ) -> Result<Option<DataType>, JsonParseError> {
        if parser.current_token() != Some(JsonToken::StartArray) {
            return Ok(None);
        }

        let mut found_data_types = IndexSet::new();
        let first_type = self.parse_data_type(parser)?;

        // Empty array
        if first_type == DataType::Unknown {
            return Ok(Some(DataType::Array(Box::new(DataType::Unknown))));
        }

        found_data_types.insert(first_type);
        while parser.current_token().is_some() {
            let data_type = self.parse_data_type(parser)?;
            if data_type == DataType::Unknown && parser.current_token() == Some(JsonToken::EndArray)
            {
                break;
            }
            found_data_types.insert(data_type);
        }

        let contained_type = self.generate_contained_type(found_data_types);
        Ok(Some(DataType::Array(Box::new(contained_type))))
    }

    fn extract_struct_type(type_: &DataType) -> Option<&Struct> {
        match type_ {
            DataType::StructRef(struct_) => Some(struct_),
            DataType::Nullable(inner) => match &**inner {
                DataType::StructRef(struct_) => Some(struct_),
                _ => None,
            },
            _ => None,
        }
    }

    /// Tries to unify multiple array types containing a similar value to a single array type.
    fn unify_array_types(types: IndexSet<DataType>) -> IndexSet<DataType> {
        if types.len() < 2
            || !types
                .iter()
                .all(|type_| matches!(type_, DataType::Array(_)))
        {
            return types;
        }

        let array_element_types: IndexSet<&DataType> = types
            .iter()
            .filter_map(|type_| match type_ {
                DataType::Array(element) => Some(&**element),
                _ => None,
            })
            .collect();

        // Ignore unknown, since it is contained in empty arrays
        let inner_types: IndexSet<&DataType> = array_element_types
            .iter()
            .map(|element| element.unwrap())
            .filter(|element| **element != DataType::Unknown)
            .collect();

        if inner_types.len() != 1 {
            return types;
        }

        let inner = inner_types[0].clone();
        let has_nullable = array_element_types
            .iter()
            .any(|element| matches!(element, DataType::Nullable(_)));
        let element = if has_nullable {
            DataType::Nullable(Box::new(inner))
        } else {
            inner
        };
        IndexSet::from([DataType::Array(Box::new(element))])
    }

    fn generate_contained_type(&mut self, contained_types: IndexSet<DataType>) -> DataType {
        let types = Self::unify_array_types(contained_types);

        let contains_nullable = types
            .iter()
            .any(|type_| matches!(type_, DataType::Nullable(_)));
        let types_without_null = types
            .iter()
            .filter(
                |type_| !matches!(type_, DataType::Nullable(inner) if **inner == DataType::Unknown),
            )
            .count();

        let struct_types: Vec<&Struct> =
            types.iter().filter_map(Self::extract_struct_type).collect();
        if types.len() == 1 {
            return types[0].clone();
        }
        if types.len() == 2 && contains_nullable {
            let non_nullable = types
                .iter()
                .find(|type_| !matches!(type_, DataType::Nullable(_)));
            if let Some(type_) = non_nullable {
                return DataType::Nullable(Box::new(type_.clone()));
            }
        }
        if struct_types.len() == types_without_null {
            let type_ = self.unify_structs(&struct_types);
            return if contains_nullable {
                DataType::Nullable(Box::new(type_))
            } else {
                type_
            };
        }
        if contains_nullable {
            DataType::Nullable(Box::new(DataType::Unknown))
        } else {
            DataType::Unknown
        }
    }

    /// Looks through a list of structs and tries to unify them to a single struct type with
    /// optional fields.
    fn unify_structs(&mut self, struct_types: &[&Struct]) -> DataType {
        // Gather all field keys
        let mut found_fields: IndexMap<&str, Vec<&DataType>> = IndexMap::new();
        for struct_ in struct_types {
            for (name, type_) in &struct_.fields {
                found_fields.entry(name).or_default().push(type_);
            }
        }

        let mut fields = IndexMap::new();
        for (name, types) in found_fields {
            let mut types: Vec<DataType> = types.into_iter().cloned().collect();
            // Add null to fields that are not inside all structs
            if types.len() < struct_types.len() {
                types.push(DataType::Nullable(Box::new(types[0].clone())));
            }
            let type_ = self.generate_contained_type(types.into_iter().collect());
            fields.insert(name.to_owned(), type_);
        }

        let struct_ = Struct::new(fields);
        self.register_struct(struct_.clone());
        DataType::StructRef(struct_)
    }

    fn parse_data_type(&mut self, parser: &mut JsonParser<'_>) -> Result<DataType, JsonParseError> {
        Ok(match parser.next_token()? {
            Some(JsonToken::StartObject) => match self.parse_struct(parser)? {
                Some(struct_) => DataType::StructRef(struct_),
                None => DataType::Unknown,
            },
            Some(JsonToken::StartArray) => self.parse_array(parser)?.unwrap_or(DataType::Unknown),
            Some(JsonToken::ValueNull) => DataType::Nullable(Box::new(DataType::Unknown)),
            Some(JsonToken::ValueFalse | JsonToken::ValueTrue) => DataType::Boolean,
            Some(JsonToken::ValueNumberInt) => DataType::Integer,
            Some(JsonToken::ValueNumberFloat) => DataType::Float,
            Some(JsonToken::ValueString) => DataType::String,
            _ => DataType::Unknown,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field_types(struct_: &Struct) -> Vec<(&str, &DataType)> {
        struct_
            .fields
            .iter()
            .map(|(name, type_)| (name.as_str(), type_))
            .collect()
    }

    #[test]
    fn rejects_malformed_input() {
        for text in [
            "",
            "[1]",
            "{",
            "{\"a\": 01}",
            "{\"a\": 1.}",
            "{,}",
            "{\"a\" 1}",
            "{\"a\": tru}",
            "{\"a\": [}",
        ] {
            assert_eq!(extract_structs_from_json(text), None, "{text}");
        }
    }

    #[test]
    fn accepts_trailing_commas_and_unifies_structs() {
        let structs =
            extract_structs_from_json(r#"{"a": [{"x": 1}, {"x": 2, "y": null},], "b": 1.5,}"#)
                .unwrap();
        assert_eq!(structs.len(), 2);
        assert_eq!(
            field_types(&structs[0]),
            [
                ("x", &DataType::Integer),
                ("y", &DataType::Nullable(Box::new(DataType::Unknown)))
            ]
        );
        assert_eq!(structs[1].fields["b"], DataType::Float);
    }

    #[test]
    fn mixed_null_and_missing_field_does_not_panic() {
        let structs = extract_structs_from_json(r#"{"a": [{"x": null}, {}]}"#).unwrap();
        assert_eq!(structs.len(), 2);
    }
}
