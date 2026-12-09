//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/Util.kt

use rover_base::ids::FileId;
use rover_cargo::cargo::CargoConstants;
use rover_cargo::manifest_edit::{self, DependencyElement};
use rover_cargo::project::workspace::Package;
use rover_db::RoverDb;
use rover_ide::framework::completion::{InsertHandler, InsertionContext, LookupElement};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{
    TomlElement, TomlFile, TomlKey, TomlKeySegment, TomlKeyValue, TomlKeyValueOwner, TomlLiteral,
    TomlLiteralKind, TomlTable, TomlTableHeader, TomlValue,
};

/// Whether the TOML support can be used. Rover's TOML syntax is part of the engine itself, so
/// unlike the external TOML plugin of IntelliJ it is always compatible.
pub fn toml_plugin_is_abi_compatible() -> bool {
    true
}

pub trait UtilFileIdExt {
    fn is_cargo_toml(&self, db: &RoverDb) -> bool;
}

impl UtilFileIdExt for FileId {
    fn is_cargo_toml(&self, db: &RoverDb) -> bool {
        db.file_path(*self)
            .is_some_and(|path| path.name() == CargoConstants::MANIFEST_FILE)
    }
}

pub trait UtilTomlKeySegmentExt {
    fn is_dependency_key(&self) -> bool;

    fn is_features_key(&self) -> bool;

    /// Whether the segment is the name of a feature in the `[features]` table of `Cargo.toml`.
    fn is_feature_def(&self, db: &RoverDb) -> bool;
}

impl UtilTomlKeySegmentExt for TomlKeySegment {
    fn is_dependency_key(&self) -> bool {
        matches!(
            self.name().as_deref(),
            Some("dependencies" | "dev-dependencies" | "build-dependencies")
        )
    }

    fn is_features_key(&self) -> bool {
        self.name().as_deref() == Some("features")
    }

    fn is_feature_def(&self, db: &RoverDb) -> bool {
        todo!()
    }
}

pub trait UtilTomlTableHeaderExt {
    fn is_dependency_list_header(&self) -> bool;

    fn is_specific_dependency_table_header(&self) -> bool;

    fn is_feature_list_header(&self) -> bool;
}

impl UtilTomlTableHeaderExt for TomlTableHeader {
    fn is_dependency_list_header(&self) -> bool {
        last_segment(self).is_some_and(|segment| segment.is_dependency_key())
    }

    fn is_specific_dependency_table_header(&self) -> bool {
        let names: Vec<TomlKeySegment> = self
            .key()
            .map(|key| key.segments().collect())
            .unwrap_or_default();
        names.len() >= 2 && names[names.len() - 2].is_dependency_key()
    }

    fn is_feature_list_header(&self) -> bool {
        last_segment(self).is_some_and(|segment| segment.is_features_key())
    }
}

fn last_segment(header: &TomlTableHeader) -> Option<TomlKeySegment> {
    header.key()?.segments().last()
}

/// Inserts `=` between key and value if missed and wraps inserted string with quotes if needed.
pub struct StringValueInsertionHandler {
    key_value: TomlKeyValue,
}

impl StringValueInsertionHandler {
    pub fn new(key_value: TomlKeyValue) -> StringValueInsertionHandler {
        StringValueInsertionHandler { key_value }
    }
}

impl InsertHandler for StringValueInsertionHandler {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, item: &LookupElement) {
        todo!()
    }
}

/// Wraps inserted string with quotes if needed.
#[derive(Debug, Clone, Copy, Default)]
pub struct StringLiteralInsertionHandler;

impl InsertHandler for StringLiteralInsertionHandler {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, item: &LookupElement) {
        todo!()
    }
}

/// The kind of the first child of the literal.
fn literal_type(literal: &TomlLiteral) -> Option<RawSyntaxKind> {
    literal
        .syntax()
        .first_child_or_token()
        .map(|child| child.kind())
}

pub trait UtilTomlKeyValueOwnerExt {
    fn get_value_with_key(&self, key: &str) -> Option<TomlValue>;
}

impl<T: TomlKeyValueOwner + ?Sized> UtilTomlKeyValueOwnerExt for T {
    fn get_value_with_key(&self, key: &str) -> Option<TomlValue> {
        self.entries()
            .find(|entry| entry.key().is_some_and(|it| it.syntax().text() == key))
            .and_then(|entry| entry.value())
    }
}

/// The key-value `position` is in, if completion is allowed at `position`: a value must be
/// absent, or the caret must be inside a literal value, which forbids completion in cases like
/// `key = "" <caret>`.
pub fn get_closest_key_value_ancestor(position: &SyntaxElement) -> Option<TomlKeyValue> {
    todo!()
}

pub trait UtilPackageExt {
    fn get_package_cargo_toml_file(&self, db: &RoverDb) -> Option<TomlFile>;
}

impl UtilPackageExt for Package {
    fn get_package_cargo_toml_file(&self, db: &RoverDb) -> Option<TomlFile> {
        todo!()
    }
}

pub trait UtilTomlElementExt {
    /// The package whose `Cargo.toml` contains the element.
    fn find_cargo_package_for_cargo_toml(&self, db: &RoverDb) -> Option<Package>;
}

impl<T: TomlElement + ?Sized> UtilTomlElementExt for T {
    fn find_cargo_package_for_cargo_toml(&self, db: &RoverDb) -> Option<Package> {
        todo!()
    }
}

fn find_dependency_by_package_name(pkg: &Package, pkg_name: &str) -> Option<Package> {
    todo!()
}

/// The `Cargo.toml` of the dependency `dep_name` of the package whose `Cargo.toml` contains
/// `element`.
pub fn find_dependency_toml_file(
    db: &RoverDb,
    element: &impl TomlElement,
    dep_name: &str,
) -> Option<TomlFile> {
    todo!()
}

pub trait UtilTomlValueExt {
    /// Consider `Cargo.toml`:
    ///
    /// ```toml
    /// [dependencies]
    /// foo = { version = "*",                 features = [] }
    /// #X                ^ returns `foo` for this value #^ and for this value
    /// ```
    ///
    /// ```toml
    /// [dependencies.foo]
    /// features = []
    ///           #^ returns `foo` for this value
    /// ```
    ///
    /// See `crate::resolve::CargoTomlDependencyFeaturesReferenceProvider`.
    fn containing_dependency_key(&self) -> Option<TomlKeySegment>;

    fn string_value(&self) -> Option<String>;
}

impl UtilTomlValueExt for TomlValue {
    fn containing_dependency_key(&self) -> Option<TomlKeySegment> {
        todo!()
    }

    fn string_value(&self) -> Option<String> {
        match self {
            TomlValue::Literal(literal) => match literal.kind()? {
                TomlLiteralKind::String(string) => string.value(),
                _ => None,
            },
            TomlValue::Array(_) | TomlValue::InlineTable(_) => None,
        }
    }
}

pub trait UtilTomlKeyExt {
    /// The dotted key with quotes removed, e.g. `dependencies.foo`.
    fn string_value(&self) -> String;
}

impl UtilTomlKeyExt for TomlKey {
    fn string_value(&self) -> String {
        self.segments()
            .map(|segment| segment.name().unwrap_or_default())
            .collect::<Vec<_>>()
            .join(".")
    }
}

pub trait UtilTomlFileExt {
    fn table_list(&self) -> Vec<TomlTable>;

    fn find_dependency_element(&self, dependency_name: &str) -> Option<DependencyElement>;

    fn find_dependency_features(&self, dependency_name: &str) -> Vec<String>;
}

impl UtilTomlFileExt for TomlFile {
    fn table_list(&self) -> Vec<TomlTable> {
        self.tables().collect()
    }

    fn find_dependency_element(&self, dependency_name: &str) -> Option<DependencyElement> {
        manifest_edit::find_dependency_element(self, dependency_name)
    }

    fn find_dependency_features(&self, dependency_name: &str) -> Vec<String> {
        manifest_edit::find_dependency_features(self, dependency_name)
    }
}
