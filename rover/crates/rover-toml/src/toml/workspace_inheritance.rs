//! Workspace inheritance in `Cargo.toml`: `key.workspace = true` in `[package]`, dependency
//! tables and `[lints]` takes the value from the manifest of the workspace root.

use rover_base::ids::FileId;
use rover_base::vfs::VfsPath;
use rover_cargo::cargo::CargoConstants;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::toml_syntax::{
    AnyTomlHeaderOwner, TomlFile, TomlHeaderOwner, TomlInlineTable, TomlKeySegment, TomlKeyValue,
    TomlKeyValueOwner, TomlLiteralKind, TomlValue,
};

use crate::json_schema::cargo_toml_schema::{key_value_path, path_keys};
use crate::toml::util::UtilTomlValueExt;

/// The key that marks an inherited value.
pub const WORKSPACE_KEY: &str = "workspace";

const DEPENDENCY_TABLES: &[&str] = &[
    "dependencies",
    "dev-dependencies",
    "build-dependencies",
    "dev_dependencies",
    "build_dependencies",
];

/// What a member manifest inherits from the workspace root.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum InheritedItem {
    /// A dependency from `[workspace.dependencies]`.
    Dependency { name: String },
    /// A key of `[package]` from `[workspace.package]`.
    PackageKey { name: String },
    /// The lint levels from `[workspace.lints]`.
    Lints,
}

impl InheritedItem {
    /// The item inherited by the value at `path` (without its trailing `workspace` key) of a
    /// member manifest.
    pub fn of_path(path: &[&str]) -> Option<InheritedItem> {
        match path {
            ["lints"] => Some(InheritedItem::Lints),
            ["package", name] => Some(InheritedItem::PackageKey {
                name: (*name).to_owned(),
            }),
            [table, name] | ["target", _, table, name] if DEPENDENCY_TABLES.contains(table) => {
                Some(InheritedItem::Dependency {
                    name: (*name).to_owned(),
                })
            }
            _ => None,
        }
    }

    /// The path of the inherited value in the manifest of the workspace root.
    pub fn root_path(&self) -> Vec<&str> {
        match self {
            InheritedItem::Dependency { name } => vec!["workspace", "dependencies", name],
            InheritedItem::PackageKey { name } => vec!["workspace", "package", name],
            InheritedItem::Lints => vec!["workspace", "lints"],
        }
    }
}

/// A `workspace = true` key-value of a member manifest.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct WorkspaceInheritance {
    /// The key-value whose key ends with `workspace`.
    pub key_value: TomlKeyValue,
    /// The `workspace` segment of the key.
    pub workspace_key: TomlKeySegment,
    pub item: InheritedItem,
}

impl WorkspaceInheritance {
    /// The inheritance declared by `key_value`, if it is `workspace = true` inheriting an item.
    pub fn of_key_value(key_value: &TomlKeyValue) -> Option<WorkspaceInheritance> {
        let workspace_key = key_value.key()?.segments().last()?;
        if workspace_key.name().as_deref() != Some(WORKSPACE_KEY) {
            return None;
        }
        let path = key_value_path(key_value)?;
        let keys = path_keys(&path)?;
        let (_, owner) = keys.split_last()?;
        Some(WorkspaceInheritance {
            key_value: key_value.clone(),
            workspace_key,
            item: InheritedItem::of_path(owner)?,
        })
    }

    /// Whether the value is `true`, the only value that inherits.
    pub fn is_enabled(&self) -> bool {
        let Some(TomlValue::Literal(literal)) = self.key_value.value() else {
            return false;
        };
        matches!(literal.kind(), Some(TomlLiteralKind::Boolean(boolean)) if boolean.value())
    }

    /// The segment naming the inherited dependency or package key: `serde` in
    /// `serde.workspace = true`, `serde = { workspace = true }` and `[dependencies.serde]`.
    pub fn name_segment(&self) -> Option<TomlKeySegment> {
        if matches!(self.item, InheritedItem::Lints) {
            return None;
        }
        let segments: Vec<TomlKeySegment> = self.key_value.key()?.segments().collect();
        if let [.., name, _] = segments.as_slice() {
            return Some(name.clone());
        }
        let owner = self.key_value.syntax().parent()?;
        if TomlInlineTable::can_cast(owner.kind()) {
            TomlKeyValue::cast(owner.parent()?)?
                .key()?
                .segments()
                .last()
        } else {
            AnyTomlHeaderOwner::cast(owner)?
                .header()?
                .key()?
                .segments()
                .last()
        }
    }

    /// The definition of the inherited item in the manifest of the workspace root.
    pub fn resolve(&self, db: &RoverDb) -> Option<ManifestEntry> {
        let file_id = self.key_value.syntax().file_id()?;
        let root = workspace_root_manifest(db, file_id)?;
        find_manifest_entry(&root, &self.item.root_path())
    }

    /// The version requirement of an inherited dependency, or the value of an inherited
    /// package key if it is a literal.
    pub fn resolved_value_text(&self, db: &RoverDb) -> Option<String> {
        let file_id = self.key_value.syntax().file_id()?;
        let root = workspace_root_manifest(db, file_id)?;
        match &self.item {
            InheritedItem::Dependency { name } => workspace_dependency_version(&root, name),
            InheritedItem::PackageKey { .. } => {
                match find_manifest_entry(&root, &self.item.root_path())?.value? {
                    TomlValue::Literal(literal) => match literal.kind()? {
                        TomlLiteralKind::String(string) => string.value(),
                        _ => Some(literal.syntax().text()),
                    },
                    TomlValue::Array(_) | TomlValue::InlineTable(_) => None,
                }
            }
            InheritedItem::Lints => None,
        }
    }
}

/// The `workspace = true` key-values of a manifest.
pub fn workspace_inheritances(file: &TomlFile) -> Vec<WorkspaceInheritance> {
    file.syntax()
        .descendants()
        .filter_map(TomlKeyValue::cast)
        .filter_map(|key_value| WorkspaceInheritance::of_key_value(&key_value))
        .collect()
}

/// A key defined in a manifest.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ManifestEntry {
    /// The last segment of the key or table header defining the key.
    pub segment: TomlKeySegment,
    /// The value of the key if it is defined by a key-value.
    pub value: Option<TomlValue>,
}

/// The first definition of the dotted key `path` in `file`: a key-value (possibly nested in
/// inline tables), a table header, or a table header or key-value implicitly defining it.
pub fn find_manifest_entry(file: &TomlFile, path: &[&str]) -> Option<ManifestEntry> {
    if let Some(entry) = find_in_entries(file.entries(), path) {
        return Some(entry);
    }
    let mut implicit = None;
    for table in file.tables() {
        let Some(segments) = table
            .header()
            .and_then(|header| header.key())
            .map(|key| key.segments().collect::<Vec<_>>())
        else {
            continue;
        };
        if segments.is_empty() {
            continue;
        }
        let names: Vec<Option<String>> = segments.iter().map(TomlKeySegment::name).collect();
        let common = names
            .iter()
            .zip(path)
            .take_while(|(name, key)| name.as_deref() == Some(**key))
            .count();
        if common == path.len() {
            let segment = segments[common - 1].clone();
            if names.len() == path.len() {
                return Some(ManifestEntry {
                    segment,
                    value: None,
                });
            }
            implicit.get_or_insert(ManifestEntry {
                segment,
                value: None,
            });
        } else if common == names.len()
            && let Some(entry) = find_in_entries(table.entries(), &path[common..])
        {
            return Some(entry);
        }
    }
    implicit
}

fn find_in_entries(
    entries: impl Iterator<Item = TomlKeyValue>,
    path: &[&str],
) -> Option<ManifestEntry> {
    if path.is_empty() {
        return None;
    }
    for key_value in entries {
        let Some(key) = key_value.key() else {
            continue;
        };
        let segments: Vec<TomlKeySegment> = key.segments().collect();
        let common = segments
            .iter()
            .zip(path)
            .take_while(|(segment, key)| segment.name().as_deref() == Some(**key))
            .count();
        if common == path.len() {
            return Some(ManifestEntry {
                segment: segments[common - 1].clone(),
                value: if segments.len() == path.len() {
                    key_value.value()
                } else {
                    None
                },
            });
        }
        if common == segments.len()
            && let Some(TomlValue::InlineTable(table)) = key_value.value()
            && let Some(entry) = find_in_entries(table.entries(), &path[common..])
        {
            return Some(entry);
        }
    }
    None
}

/// The keys of the table at the dotted key `path` of `file`, in the order of their
/// definitions.
pub fn manifest_table_keys(file: &TomlFile, path: &[&str]) -> Vec<String> {
    let mut keys = Vec::new();
    collect_entry_keys(file.entries(), path, &mut keys);
    for table in file.tables() {
        let Some(names) = table
            .header()
            .and_then(|header| header.key())
            .and_then(|key| {
                key.segments()
                    .map(|it| it.name())
                    .collect::<Option<Vec<_>>>()
            })
        else {
            continue;
        };
        if names.len() > path.len() && names.iter().zip(path).all(|(name, key)| name == key) {
            push_unique(&mut keys, &names[path.len()]);
        } else if names.len() <= path.len() && names.iter().zip(path).all(|(name, key)| name == key)
        {
            collect_entry_keys(table.entries(), &path[names.len()..], &mut keys);
        }
    }
    keys
}

fn collect_entry_keys(
    entries: impl Iterator<Item = TomlKeyValue>,
    path: &[&str],
    keys: &mut Vec<String>,
) {
    for key_value in entries {
        let Some(names) = key_value.key().and_then(|key| {
            key.segments()
                .map(|it| it.name())
                .collect::<Option<Vec<_>>>()
        }) else {
            continue;
        };
        let common = names
            .iter()
            .zip(path)
            .take_while(|(name, key)| name == key)
            .count();
        if common == path.len() && names.len() > path.len() {
            push_unique(keys, &names[path.len()]);
        } else if common == names.len()
            && let Some(TomlValue::InlineTable(table)) = key_value.value()
        {
            collect_entry_keys(table.entries(), &path[common..], keys);
        }
    }
}

fn push_unique(keys: &mut Vec<String>, key: &str) {
    if !keys.iter().any(|it| it == key) {
        keys.push(key.to_owned());
    }
}

/// The version requirement of the dependency `name` of `[workspace.dependencies]`.
pub(crate) fn workspace_dependency_version(root: &TomlFile, name: &str) -> Option<String> {
    let entry = find_manifest_entry(root, &["workspace", "dependencies", name])?;
    if let Some(value) = &entry.value
        && let Some(version) = value.string_value()
    {
        return Some(version);
    }
    find_manifest_entry(root, &["workspace", "dependencies", name, "version"])?
        .value?
        .string_value()
}

/// Whether `file` is the manifest of a workspace root, i.e. has a `[workspace]` table.
pub(crate) fn is_workspace_root(file: &TomlFile) -> bool {
    file.syntax()
        .children()
        .filter_map(AnyTomlHeaderOwner::cast)
        .any(|table| {
            table
                .header()
                .and_then(|header| header.key())
                .and_then(|key| key.segments().next())
                .and_then(|segment| segment.name())
                .as_deref()
                == Some(WORKSPACE_KEY)
        })
        || find_in_entries(file.entries(), &[WORKSPACE_KEY]).is_some()
}

/// The manifest of the root of the workspace the manifest `file_id` belongs to, found like
/// Cargo does: the manifest itself if it declares a workspace, the manifest in the directory of
/// `package.workspace`, or the closest manifest declaring a workspace in a parent directory.
pub fn workspace_root_manifest(db: &RoverDb, file_id: FileId) -> Option<TomlFile> {
    let file = db.parse_toml_file(file_id)?;
    if is_workspace_root(&file) {
        return Some(file);
    }
    let directory = db.file_path(file_id)?.parent()?;
    if let Some(root_directory) = find_manifest_entry(&file, &["package", WORKSPACE_KEY])
        .and_then(|entry| entry.value)
        .and_then(|value| value.string_value())
    {
        return manifest_in(db, &resolve_relative(&directory, &root_directory)?);
    }
    let mut directory = directory.parent();
    while let Some(current) = directory {
        if let Some(manifest) = manifest_in(db, &current)
            && is_workspace_root(&manifest)
        {
            return Some(manifest);
        }
        directory = current.parent();
    }
    None
}

fn manifest_in(db: &RoverDb, directory: &VfsPath) -> Option<TomlFile> {
    let manifest = db
        .vfs()
        .find_file(&directory.join(CargoConstants::MANIFEST_FILE))?;
    db.parse_toml_file(manifest.file_id())
}

fn resolve_relative(base: &VfsPath, relative: &str) -> Option<VfsPath> {
    let mut path = base.clone();
    for part in relative.split(['/', '\\']) {
        match part {
            "" | "." => {}
            ".." => path = path.parent()?,
            _ => path = path.join(part),
        }
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use rover_syntax::toml_syntax::TomlPsiFactory;

    use super::*;

    fn inherited_items(text: &str) -> Vec<(InheritedItem, Option<String>)> {
        workspace_inheritances(&TomlPsiFactory::create_file(text))
            .into_iter()
            .map(|it| (it.item.clone(), it.name_segment().and_then(|it| it.name())))
            .collect()
    }

    fn dependency(name: &str) -> InheritedItem {
        InheritedItem::Dependency {
            name: name.to_owned(),
        }
    }

    #[test]
    fn finds_inherited_items() {
        let items = inherited_items(
            r#"
[package]
version.workspace = true
edition = { workspace = true }

[dependencies]
serde.workspace = true
tokio = { workspace = true, features = ["rt"] }

[dev-dependencies.regex]
workspace = true

[target.'cfg(unix)'.dependencies]
libc.workspace = true

[lints]
workspace = true

[workspace.dependencies]
foo.workspace = true
"#,
        );
        assert_eq!(
            items,
            [
                (
                    InheritedItem::PackageKey {
                        name: "version".to_owned()
                    },
                    Some("version".to_owned())
                ),
                (
                    InheritedItem::PackageKey {
                        name: "edition".to_owned()
                    },
                    Some("edition".to_owned())
                ),
                (dependency("serde"), Some("serde".to_owned())),
                (dependency("tokio"), Some("tokio".to_owned())),
                (dependency("regex"), Some("regex".to_owned())),
                (dependency("libc"), Some("libc".to_owned())),
                (InheritedItem::Lints, None),
            ]
        );
    }

    #[test]
    fn finds_entries_of_the_root_manifest() {
        let root = TomlPsiFactory::create_file(
            r#"
[workspace]
members = ["a"]

[workspace.package]
version = "0.3.0"

[workspace.dependencies]
serde = "1.0.210"
tokio = { version = "1.40", features = ["full"] }
regex.version = "1.11"

[workspace.dependencies.log]
version = "0.4"

[workspace.lints.rust]
unsafe_code = "forbid"
"#,
        );
        assert!(is_workspace_root(&root));
        assert_eq!(
            manifest_table_keys(&root, &["workspace", "dependencies"]),
            ["serde", "tokio", "regex", "log"]
        );
        assert_eq!(
            manifest_table_keys(&root, &["workspace", "package"]),
            ["version"]
        );
        assert_eq!(
            workspace_dependency_version(&root, "serde").as_deref(),
            Some("1.0.210")
        );
        assert_eq!(
            workspace_dependency_version(&root, "tokio").as_deref(),
            Some("1.40")
        );
        assert_eq!(
            workspace_dependency_version(&root, "regex").as_deref(),
            Some("1.11")
        );
        assert_eq!(
            workspace_dependency_version(&root, "log").as_deref(),
            Some("0.4")
        );
        assert_eq!(workspace_dependency_version(&root, "missing"), None);
        let lints = find_manifest_entry(&root, &["workspace", "lints"]).unwrap();
        assert_eq!(lints.segment.name().as_deref(), Some("lints"));
        let version = find_manifest_entry(&root, &["workspace", "package", "version"]).unwrap();
        assert_eq!(
            version.value.and_then(|it| it.string_value()).as_deref(),
            Some("0.3.0")
        );
    }
}
