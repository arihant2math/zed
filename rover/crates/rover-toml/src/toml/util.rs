//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/Util.kt

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_cargo::cargo::CargoConstants;
use rover_cargo::manifest_edit::{self, DependencyElement};
use rover_cargo::project::workspace::Package;
use rover_core::psi::ext::RsElementFileIdExt;
use rover_db::RoverDb;
use rover_ide::framework::action::find_element_at;
use rover_ide::framework::completion::{InsertHandler, InsertionContext, LookupElement};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::green::RawSyntaxKind;
use rover_syntax::red::{SyntaxElement, SyntaxNode, SyntaxToken};
use rover_syntax::toml_syntax::{
    TOML_STRING_LITERALS, TomlElement, TomlFile, TomlHeaderOwner, TomlKey, TomlKeySegment,
    TomlKeyValue, TomlKeyValueOwner, TomlLiteral, TomlLiteralKind, TomlSyntaxKind, TomlTable,
    TomlTableHeader, TomlValue, parse_toml_file,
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
        let Some(table) = self
            .syntax()
            .parent()
            .and_then(|key| key.parent())
            .and_then(TomlKeyValue::cast)
            .and_then(|key_value| key_value.syntax().parent())
            .and_then(TomlTable::cast)
        else {
            return false;
        };
        table
            .header()
            .is_some_and(|header| header.is_feature_list_header())
            && table
                .syntax()
                .file_id()
                .is_some_and(|file_id| file_id.is_cargo_toml(db))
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
    fn handle_insert(&self, context: &mut InsertionContext<'_>, _item: &LookupElement) {
        let mut start_offset = context.start_offset();
        let value = element_at_tail(context)
            .and_then(|leaf| leaf.parent_ancestors().find_map(TomlValue::cast));
        let has_eq = self
            .key_value
            .syntax()
            .children_with_tokens()
            .any(|child| child.kind() == TomlSyntaxKind::EQ.raw());
        let has_quotes = value.is_some_and(|value| match &value {
            TomlValue::Literal(literal) => !is_number(literal),
            TomlValue::Array(_) | TomlValue::InlineTable(_) => true,
        });

        if !has_eq {
            let eq_offset = if has_quotes {
                start_offset
                    .checked_sub(TextSize::from(1))
                    .unwrap_or(start_offset)
            } else {
                start_offset
            };
            if !insert_string(context, eq_offset, "= ") {
                return;
            }
            if let Err(err) = context.commit_document() {
                tracing::debug!("failed to commit the document: {err}");
            }
            start_offset += TextSize::of("= ");
        }

        if !has_quotes {
            wrap_in_quotes(context, start_offset);
        }
    }
}

/// Wraps inserted string with quotes if needed.
#[derive(Debug, Clone, Copy, Default)]
pub struct StringLiteralInsertionHandler;

impl InsertHandler for StringLiteralInsertionHandler {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, _item: &LookupElement) {
        let Some(leaf) = element_at_tail(context) else {
            return;
        };
        let has_quotes = TOML_STRING_LITERALS.contains(leaf.kind())
            && leaf
                .parent()
                .is_some_and(|parent| TomlLiteral::can_cast(parent.kind()));

        if !has_quotes {
            let start_offset = context.start_offset();
            wrap_in_quotes(context, start_offset);
        }
    }
}

fn wrap_in_quotes(context: &mut InsertionContext<'_>, start_offset: TextSize) {
    if insert_string(context, start_offset, "\"") {
        let end_offset = context.selection_end_offset();
        insert_string(context, end_offset, "\"");
    }
}

fn insert_string(context: &mut InsertionContext<'_>, offset: TextSize, text: &str) -> bool {
    match context.editor.insert_string(offset, text) {
        Ok(()) => true,
        Err(err) => {
            tracing::debug!("failed to insert `{text}` at {offset:?}: {err}");
            false
        }
    }
}

/// The leaf at the end of the inserted text, IntelliJ's `InsertionContext.getElementOfType`
/// for `PsiElement`.
fn element_at_tail(context: &InsertionContext<'_>) -> Option<SyntaxToken> {
    let offset = context.tail_offset().checked_sub(TextSize::from(1))?;
    find_element_at(&current_syntax(context), offset)
}

/// The syntax tree of the current text of the document being completed in: the tree of the
/// file if the document is committed, a detached tree of the text otherwise.
fn current_syntax(context: &InsertionContext<'_>) -> SyntaxNode {
    let document = context.document();
    let file_id = document.file_id();
    if !document.is_modified()
        && let Some(file) = context.db.parse_toml_file(file_id)
        && file.syntax().text_range().len() == document.len()
    {
        return file.syntax().clone();
    }
    parse_toml_file(document.text(), file_id).syntax().clone()
}

fn is_number(literal: &TomlLiteral) -> bool {
    literal_type(literal).is_some_and(|kind| {
        kind == TomlSyntaxKind::INTEGER.raw() || kind == TomlSyntaxKind::FLOAT.raw()
    })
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
    let parent = position.parent()?;
    let Some(key_value) = parent.ancestors().find_map(TomlKeyValue::cast) else {
        tracing::error!("position outside of a TOML key-value");
        return None;
    };
    let accepts = match key_value.value() {
        None => true,
        Some(TomlValue::Literal(literal)) => {
            let value = literal.syntax();
            match position {
                SyntaxElement::Node(node) => node.ancestors().any(|it| it == *value),
                SyntaxElement::Token(_) => parent.ancestors().any(|it| it == *value),
            }
        }
        Some(TomlValue::Array(_) | TomlValue::InlineTable(_)) => false,
    };
    accepts.then_some(key_value)
}

pub trait UtilPackageExt {
    fn get_package_cargo_toml_file(&self, db: &RoverDb) -> Option<TomlFile>;
}

impl UtilPackageExt for Package {
    fn get_package_cargo_toml_file(&self, db: &RoverDb) -> Option<TomlFile> {
        db.parse_toml_file(package_cargo_toml_file_id(db, self)?)
    }
}

fn package_cargo_toml_file_id(db: &RoverDb, pkg: &Package) -> Option<FileId> {
    let manifest = db
        .vfs()
        .find_file(&pkg.content_root())?
        .find_child(CargoConstants::MANIFEST_FILE)?;
    Some(manifest.file_id())
}

pub trait UtilTomlElementExt {
    /// The package whose `Cargo.toml` contains the element.
    fn find_cargo_package_for_cargo_toml(&self, db: &RoverDb) -> Option<Package>;
}

impl<T: TomlElement + ?Sized> UtilTomlElementExt for T {
    fn find_cargo_package_for_cargo_toml(&self, db: &RoverDb) -> Option<Package> {
        let file_id = self.syntax().file_id()?;
        file_id
            .find_cargo_package(db)
            .filter(|pkg| package_cargo_toml_file_id(db, pkg) == Some(file_id))
    }
}

fn find_dependency_by_package_name(pkg: &Package, pkg_name: &str) -> Option<Package> {
    pkg.dependencies()
        .find(|dep| dep.cargo_feature_dependency_package_name() == pkg_name)
        .map(|dep| dep.pkg())
}

/// The `Cargo.toml` of the dependency `dep_name` of the package whose `Cargo.toml` contains
/// `element`.
pub fn find_dependency_toml_file(
    db: &RoverDb,
    element: &impl TomlElement,
    dep_name: &str,
) -> Option<TomlFile> {
    element
        .find_cargo_package_for_cargo_toml(db)
        .and_then(|pkg| find_dependency_by_package_name(&pkg, dep_name))
        .and_then(|pkg| pkg.get_package_cargo_toml_file(db))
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
        let parent_parent = self.syntax().parent()?.parent()?;
        if let Some(table) = TomlTable::cast(parent_parent.clone()) {
            // [dependencies.foo]
            table.header()?.key()?.segments().last()
        } else {
            // [dependencies]
            // foo = { ... }
            let mut segments = TomlKeyValue::cast(parent_parent.parent()?)?
                .key()?
                .segments();
            let segment = segments.next()?;
            segments.next().is_none().then_some(segment)
        }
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
