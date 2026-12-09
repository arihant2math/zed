//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/CargoDependencyCrateVisitor.kt

use indexmap::IndexMap;
use rover_db::RoverDb;
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::{TomlKeyValue, TomlKeyValueOwner, TomlTable, TomlValue};

use crate::inspections::toml_local_inspection_tool_base::TomlVisitor;

/// Visits the dependencies declared in a `Cargo.toml`, both in dependency tables
/// (`[dependencies]`, `[target.'cfg(unix)'.dev-dependencies]`, ...) and in specific dependency
/// tables (`[dependencies.foo]`).
pub trait CargoDependencyCrateVisitor {
    fn visit_dependency(&mut self, db: &RoverDb, dependency: DependencyCrate);
}

impl<T: CargoDependencyCrateVisitor + ?Sized> TomlVisitor for T {
    fn visit_key_value(&mut self, db: &RoverDb, element: &TomlKeyValue) {
        todo!()
    }

    fn visit_table(&mut self, db: &RoverDb, element: &TomlTable) {
        todo!()
    }
}

fn collect_properties(owner: &impl TomlKeyValueOwner) -> IndexMap<String, TomlValue> {
    todo!()
}

/// A dependency of a `Cargo.toml`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DependencyCrate {
    /// The name of the crate, the value of `package` for renamed dependencies.
    pub crate_name: String,
    /// The key segment or the `package` value naming the crate.
    pub crate_name_element: SyntaxNode,
    pub properties: IndexMap<String, TomlValue>,
}

impl DependencyCrate {
    const FOREIGN_PROPERTIES: [&'static str; 3] = ["git", "path", "registry"];

    pub fn new(
        crate_name: String,
        crate_name_element: SyntaxNode,
        properties: IndexMap<String, TomlValue>,
    ) -> DependencyCrate {
        DependencyCrate {
            crate_name,
            crate_name_element,
            properties,
        }
    }

    /// Whether the crate comes from another source than crates.io.
    pub fn is_foreign(&self) -> bool {
        self.properties
            .keys()
            .any(|key| Self::FOREIGN_PROPERTIES.contains(&key.as_str()))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum DependencyTable {
    /// `[dependencies]`, `[x86.dev-dependencies]`, etc.
    General,
    /// `[dependencies.crate]`.
    Specific {
        crate_name: String,
        crate_name_element: SyntaxNode,
    },
}

impl DependencyTable {
    fn from_toml_table(table: &TomlTable) -> Option<DependencyTable> {
        todo!()
    }
}

/// The first entry whose key starts with `package`.
fn get_package_key_value(owner: &impl TomlKeyValueOwner) -> Option<TomlKeyValue> {
    todo!()
}
