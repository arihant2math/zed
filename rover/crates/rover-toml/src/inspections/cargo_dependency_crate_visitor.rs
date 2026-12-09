//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/CargoDependencyCrateVisitor.kt

use indexmap::IndexMap;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxNode;
use rover_syntax::toml_syntax::{
    TomlHeaderOwner, TomlKey, TomlKeyValue, TomlKeyValueOwner, TomlLiteralKind, TomlTable,
    TomlValue,
};

use crate::inspections::toml_local_inspection_tool_base::TomlVisitor;
use crate::toml::util::{UtilTomlKeySegmentExt, UtilTomlValueExt};

/// Visits the dependencies declared in a `Cargo.toml`, both in dependency tables
/// (`[dependencies]`, `[target.'cfg(unix)'.dev-dependencies]`, ...) and in specific dependency
/// tables (`[dependencies.foo]`).
pub trait CargoDependencyCrateVisitor {
    fn visit_dependency(&mut self, db: &RoverDb, dependency: DependencyCrate);
}

impl<T: CargoDependencyCrateVisitor + ?Sized> TomlVisitor for T {
    fn visit_key_value(&mut self, db: &RoverDb, element: &TomlKeyValue) {
        let Some(table) = element.syntax().parent().and_then(TomlTable::cast) else {
            return;
        };
        let Some(DependencyTable::General) = DependencyTable::from_toml_table(&table) else {
            return;
        };

        let Some(segment) = element.key().and_then(|key| key.segments().next()) else {
            return;
        };
        let Some(name) = segment.name() else {
            return;
        };
        let Some(value) = element.value() else {
            return;
        };
        match &value {
            TomlValue::Literal(literal)
                if matches!(literal.kind(), Some(TomlLiteralKind::String(_))) =>
            {
                let properties = IndexMap::from([("version".to_owned(), value.clone())]);
                self.visit_dependency(
                    db,
                    DependencyCrate::new(name, segment.syntax().clone(), properties),
                );
            }
            TomlValue::InlineTable(inline_table) => {
                let (original_name_element, original_name) =
                    match get_package_key_value(inline_table) {
                        Some(package) => {
                            let value = package.value();
                            let name = value.as_ref().and_then(|value| value.string_value());
                            (value.map(|value| value.syntax().clone()), name)
                        }
                        None => (Some(segment.syntax().clone()), Some(name)),
                    };
                if let (Some(original_name), Some(original_name_element)) =
                    (original_name, original_name_element)
                {
                    self.visit_dependency(
                        db,
                        DependencyCrate::new(
                            original_name,
                            original_name_element,
                            collect_properties(inline_table),
                        ),
                    );
                }
            }
            _ => {}
        }
    }

    fn visit_table(&mut self, db: &RoverDb, element: &TomlTable) {
        let Some(DependencyTable::Specific {
            crate_name,
            crate_name_element,
        }) = DependencyTable::from_toml_table(element)
        else {
            return;
        };

        self.visit_dependency(
            db,
            DependencyCrate::new(crate_name, crate_name_element, collect_properties(element)),
        );
    }
}

fn collect_properties(owner: &impl TomlKeyValueOwner) -> IndexMap<String, TomlValue> {
    owner
        .entries()
        .filter_map(|entry| {
            let name = key_name(&entry.key()?)?;
            let value = entry.value()?;
            Some((name, value))
        })
        .collect()
}

/// The dotted key with quotes removed, `None` if a segment is not a valid name.
fn key_name(key: &TomlKey) -> Option<String> {
    let names = key
        .segments()
        .map(|segment| segment.name())
        .collect::<Option<Vec<_>>>()?;
    Some(names.join("."))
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
        let key = table.header()?.key()?;
        let segments: Vec<_> = key.segments().collect();
        let dependency_name_index = segments
            .iter()
            .position(|segment| segment.is_dependency_key());

        match dependency_name_index {
            // `[dependencies]`, `[x86.dev-dependencies]`, etc.
            Some(index) if index + 1 == segments.len() => Some(DependencyTable::General),
            None if segments.is_empty() => Some(DependencyTable::General),
            // `[dependencies.crate]`
            Some(index) => {
                let (name_element, name) = match get_package_key_value(table) {
                    Some(package) => {
                        let value = package.value();
                        let name = value.as_ref().and_then(|value| value.string_value());
                        (value.map(|value| value.syntax().clone()), name)
                    }
                    None => {
                        let segment = segments.get(index + 1);
                        (
                            segment.map(|segment| segment.syntax().clone()),
                            segment.and_then(|segment| segment.name()),
                        )
                    }
                };
                Some(DependencyTable::Specific {
                    crate_name: name?,
                    crate_name_element: name_element?,
                })
            }
            None => None,
        }
    }
}

/// The first entry whose key starts with `package`.
fn get_package_key_value(owner: &impl TomlKeyValueOwner) -> Option<TomlKeyValue> {
    owner.entries().find(|entry| {
        entry
            .key()
            .and_then(|key| key.segments().next())
            .and_then(|segment| segment.name())
            .as_deref()
            == Some("package")
    })
}
