//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/completion/RsTomlKeysCompletionProvider.kt

use rover_base::text::TextSize;
use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertHandler, InsertionContext,
    LookupElement,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::red::SyntaxElement;
use rover_syntax::toml_syntax::{
    TomlArrayTable, TomlFile, TomlKey, TomlKeySegment, TomlKeyValue, TomlSyntaxKind,
    TomlTableHeader,
};

use crate::json_schema::cargo_toml_schema::{
    CargoTomlSchema, SchemaNode, SchemaTypes, TomlPathSegment, entries_owner_path, key_segments,
};
use crate::toml::cargo_toml_psi_pattern::CargoTomlPsiPattern;
use crate::toml::workspace_inheritance::WORKSPACE_KEY;

/// Completes the table names and keys of `Cargo.toml` from the bundled schema of Cargo
/// manifests.
///
/// Table headers are completed with the tables (or arrays of tables in `[[...]]`) of their
/// parent, keys with the keys of their table. Keys at the top level of the file that can only
/// be tables are inserted as `[table]` or `[[table]]` headers.
#[derive(Debug, Default)]
pub struct CargoTomlKeysCompletionProvider;

impl CargoTomlKeysCompletionProvider {
    pub fn new() -> CargoTomlKeysCompletionProvider {
        CargoTomlKeysCompletionProvider
    }
}

impl CompletionProvider for CargoTomlKeysCompletionProvider {
    fn add_completion_variants(
        &self,
        _db: &RoverDb,
        parameters: &CompletionParameters,
        _context: &ProcessingContext,
        result: &mut CompletionResultSet,
    ) {
        let Some(segment) = parameters.position.parent().and_then(TomlKeySegment::cast) else {
            return;
        };
        let Some(key) = segment.syntax().parent().and_then(TomlKey::cast) else {
            return;
        };
        let Some(parent) = key.syntax().parent() else {
            return;
        };
        let Some(preceding) = preceding_segments(&key, &segment) else {
            return;
        };
        let mut result = result.with_prefix_matcher(&segment_prefix(&segment, parameters.offset));
        let schema = CargoTomlSchema::get();

        if let Some(header) = TomlTableHeader::cast(parent.clone()) {
            let is_last = key.segments().last().as_ref() == Some(&segment);
            let is_array = header
                .syntax()
                .parent()
                .is_some_and(|table| TomlArrayTable::can_cast(table.kind()));
            for (name, node) in properties(&schema.nodes_at(&preceding)) {
                let suitable = if !is_last {
                    node.accepts(SchemaTypes::OBJECT) || node.is_array_of_tables()
                } else if is_array {
                    node.accepts_array_of_tables()
                } else {
                    node.accepts(SchemaTypes::OBJECT)
                };
                if suitable {
                    result.add_element(LookupElement::create(name));
                }
            }
        } else if let Some(key_value) = TomlKeyValue::cast(parent) {
            if CargoTomlPsiPattern::on_dependency()
                .accepts(&SyntaxElement::Node(key_value.syntax().clone()))
                || follows_incomplete_key_value(&key_value)
            {
                return;
            }
            let Some(owner) = key_value.syntax().parent() else {
                return;
            };
            let Some(mut path) = entries_owner_path(&owner) else {
                return;
            };
            let at_top_level = TomlFile::can_cast(owner.kind()) && preceding.is_empty();
            let defined = if preceding.is_empty() {
                defined_keys(&key_value)
            } else {
                Vec::new()
            };
            path.extend(preceding);
            for (name, node) in properties(&schema.nodes_at(&path)) {
                if defined.iter().any(|it| it == name) {
                    continue;
                }
                result.add_element(key_lookup_element(name, node, at_top_level));
            }
        }
    }
}

/// The non-deprecated keys declared by `nodes`.
fn properties<'s>(nodes: &[SchemaNode<'s>]) -> Vec<(&'s str, SchemaNode<'s>)> {
    let mut result: Vec<(&'s str, SchemaNode<'s>)> = Vec::new();
    for node in nodes {
        for (name, property) in node.properties() {
            if !property.is_deprecated() && result.iter().all(|(it, _)| *it != name) {
                result.push((name, property));
            }
        }
    }
    result
}

fn key_lookup_element(name: &str, node: SchemaNode<'_>, at_top_level: bool) -> LookupElement {
    let header = if !at_top_level || node.is_any() {
        None
    } else if node.is_array_of_tables() {
        Some(("[[", "]]"))
    } else if node.types() == SchemaTypes::OBJECT {
        Some(("[", "]"))
    } else {
        None
    };
    if let Some((open, close)) = header {
        return LookupElement::create(name)
            .with_presentable_text(format!("{open}{name}{close}"))
            .with_insert_handler(TableHeaderInsertHandler { open, close });
    }
    let element = LookupElement::create(name);
    if name == WORKSPACE_KEY && node.types() == SchemaTypes::BOOLEAN {
        return element
            .with_tail_text(" = true", true)
            .with_insert_handler(KeyValueInsertHandler { value: "true" });
    }
    element
}

/// Whether `key_value` is on the line of a key-value without a value, like the dummy
/// identifier in `version = <caret>` parsed as a key.
pub(crate) fn follows_incomplete_key_value(key_value: &TomlKeyValue) -> bool {
    std::iter::successors(key_value.syntax().prev_sibling_or_token(), |it| {
        it.prev_sibling_or_token()
    })
    .find(|it| it.kind() != TomlSyntaxKind::WHITESPACE.raw())
    .and_then(|it| it.into_node())
    .and_then(TomlKeyValue::cast)
    .is_some_and(|previous| {
        previous
            .syntax()
            .children()
            .any(|child| child.kind() == TomlSyntaxKind::ERROR.raw())
    })
}

/// The names of the segments of `key` before `segment`.
fn preceding_segments(key: &TomlKey, segment: &TomlKeySegment) -> Option<Vec<TomlPathSegment>> {
    let segments = key_segments(key)?;
    let index = key.segments().position(|it| it == *segment)?;
    Some(segments[..index].to_vec())
}

/// The text of `segment` before the caret, without the opening quote of a quoted segment.
fn segment_prefix(segment: &TomlKeySegment, offset: TextSize) -> String {
    let range = segment.syntax().text_range();
    let text = segment.syntax().text();
    let end = offset
        .checked_sub(range.start())
        .map_or(0, usize::from)
        .min(text.len());
    text.get(..end)
        .unwrap_or_default()
        .trim_start_matches(['"', '\''])
        .to_owned()
}

/// The first segments of the keys of the other entries of the table of `key_value`.
fn defined_keys(key_value: &TomlKeyValue) -> Vec<String> {
    let Some(owner) = key_value.syntax().parent() else {
        return Vec::new();
    };
    owner
        .children()
        .filter_map(TomlKeyValue::cast)
        .filter(|it| it != key_value)
        .filter_map(|it| it.key()?.segments().next()?.name())
        .collect()
}

/// Turns a completed top-level key into the header of a table or of an array of tables.
struct TableHeaderInsertHandler {
    open: &'static str,
    close: &'static str,
}

impl InsertHandler for TableHeaderInsertHandler {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, _item: &LookupElement) {
        let start = context.start_offset();
        let end = context.tail_offset();
        let inserted = context
            .editor
            .insert_string(end, self.close)
            .and_then(|()| context.editor.insert_string(start, self.open));
        match inserted {
            Ok(()) => context
                .editor
                .move_caret_to_offset(end + TextSize::of(self.open) + TextSize::of(self.close)),
            Err(error) => tracing::error!("failed to insert a table header: {error:?}"),
        }
    }
}

/// Inserts ` = value` after a completed key unless it already has a value.
struct KeyValueInsertHandler {
    value: &'static str,
}

impl InsertHandler for KeyValueInsertHandler {
    fn handle_insert(&self, context: &mut InsertionContext<'_>, _item: &LookupElement) {
        insert_key_value_tail(context, self.value);
    }
}

/// Inserts ` = value` at the end of the completed key and moves the caret after it, unless the
/// key is already followed by `=`.
pub(crate) fn insert_key_value_tail(context: &mut InsertionContext<'_>, value: &str) {
    let has_value = context.editor.text()[usize::from(context.tail_offset())..]
        .trim_start_matches([' ', '\t'])
        .starts_with('=');
    if has_value {
        return;
    }
    let end = context.tail_offset();
    let text = format!(" = {value}");
    match context.editor.insert_string(end, &text) {
        Ok(()) => context
            .editor
            .move_caret_to_offset(end + TextSize::of(text.as_str())),
        Err(error) => tracing::error!("failed to insert `{text}`: {error:?}"),
    }
}
