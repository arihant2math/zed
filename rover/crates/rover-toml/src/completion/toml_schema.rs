//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/TomlSchema.kt

use rover_syntax::ast_traits::AstNode;
use rover_syntax::toml_syntax::{
    AnyTomlKeyValueOwner, TomlHeaderOwner, TomlKeyValueOwner, TomlPsiFactory,
};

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
        let toml = TomlPsiFactory::create_file(example);
        let tables = toml
            .syntax()
            .children()
            .filter_map(AnyTomlKeyValueOwner::cast)
            .filter_map(|it| schema(&it))
            .collect();
        TomlSchema { tables }
    }
}

fn schema(owner: &AnyTomlKeyValueOwner) -> Option<TomlTableSchema> {
    let (header, is_array) = match owner {
        AnyTomlKeyValueOwner::Table(table) => (table.header(), false),
        AnyTomlKeyValueOwner::ArrayTable(table) => (table.header(), true),
        AnyTomlKeyValueOwner::InlineTable(_) => return None,
    };
    let name = header?.key()?.segments().next()?.name()?;

    let keys = owner
        .entries()
        .filter_map(|it| Some(it.key()?.syntax().text()))
        .filter(|it| it != "foo")
        .collect();
    Some(TomlTableSchema { name, is_array, keys })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct TomlTableSchema {
    name: String,
    is_array: bool,
    keys: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tables_and_keys() {
        let schema = TomlSchema::parse(
            "[package]\nname = \"x\"\nfoo = 1\n[[bin]]\npath = \"a\"\n[dependencies.foo]\nversion = \"1\"\n",
        );
        assert_eq!(schema.top_level_keys(false), ["package", "dependencies"]);
        assert_eq!(schema.top_level_keys(true), ["bin"]);
        assert_eq!(schema.keys_for_table("package"), ["name"]);
        assert_eq!(schema.keys_for_table("bin"), ["path"]);
        assert!(schema.keys_for_table("missing").is_empty());
    }
}
