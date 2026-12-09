//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/TomlSchema.kt

use rover_syntax::toml_syntax::AnyTomlKeyValueOwner;

/// The tables and their keys of an example TOML file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TomlSchema {
    tables: Vec<TomlTableSchema>,
}

impl TomlSchema {
    pub fn top_level_keys(&self, is_array: bool) -> Vec<String> {
        self.tables
            .iter()
            .filter(|it| it.is_array == is_array)
            .map(|it| it.name.clone())
            .collect()
    }

    pub fn keys_for_table(&self, table_name: &str) -> Vec<String> {
        self.tables
            .iter()
            .find(|it| it.name == table_name)
            .map(|it| it.keys.clone())
            .unwrap_or_default()
    }

    pub fn parse(example: &str) -> TomlSchema {
        todo!()
    }
}

fn schema(owner: &AnyTomlKeyValueOwner) -> Option<TomlTableSchema> {
    todo!()
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TomlTableSchema {
    name: String,
    is_array: bool,
    keys: Vec<String>,
}
