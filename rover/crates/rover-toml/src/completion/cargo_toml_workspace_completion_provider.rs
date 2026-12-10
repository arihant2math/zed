//! Completes `name.workspace = true` for the dependencies and package keys the manifest of the
//! workspace root defines.

use rover_db::RoverDb;
use rover_ide::framework::completion::{
    CompletionParameters, CompletionProvider, CompletionResultSet, InsertionContext, LookupElement,
};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::pattern::ProcessingContext;
use rover_syntax::toml_syntax::{TomlKey, TomlKeySegment, TomlKeyValue};

use crate::completion::rs_toml_keys_completion_provider::{
    follows_incomplete_key_value, insert_key_value_tail,
};
use crate::json_schema::cargo_toml_schema::{
    CargoTomlSchema, TomlPathSegment, entries_owner_path, path_keys,
};
use crate::toml::workspace_inheritance::{
    InheritedItem, WORKSPACE_KEY, manifest_table_keys, workspace_root_manifest,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct CargoTomlWorkspaceCompletionProvider;

impl CompletionProvider for CargoTomlWorkspaceCompletionProvider {
    fn add_completion_variants(
        &self,
        db: &RoverDb,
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
        if key.segments().next().as_ref() != Some(&segment) {
            return;
        }
        let Some(key_value) = key.syntax().parent().and_then(TomlKeyValue::cast) else {
            return;
        };
        if follows_incomplete_key_value(&key_value) {
            return;
        }
        let Some(owner) = key_value.syntax().parent() else {
            return;
        };
        let Some(owner_path) = entries_owner_path(&owner) else {
            return;
        };
        let Some(mut item_path) = path_keys(&owner_path) else {
            return;
        };
        item_path.push("");
        let Some(item) = InheritedItem::of_path(&item_path) else {
            return;
        };
        let Some(root) = key_value
            .syntax()
            .file_id()
            .and_then(|file_id| workspace_root_manifest(db, file_id))
        else {
            return;
        };
        let defined: Vec<String> = owner
            .children()
            .filter_map(TomlKeyValue::cast)
            .filter(|it| *it != key_value)
            .filter_map(|it| it.key()?.segments().next()?.name())
            .collect();
        let candidates = match item {
            InheritedItem::Dependency { .. } => {
                manifest_table_keys(&root, &["workspace", "dependencies"])
            }
            InheritedItem::PackageKey { .. } => {
                let schema = CargoTomlSchema::get();
                manifest_table_keys(&root, &["workspace", "package"])
                    .into_iter()
                    .filter(|name| {
                        let path = [
                            TomlPathSegment::Key("package".to_owned()),
                            TomlPathSegment::Key(name.clone()),
                        ];
                        schema
                            .nodes_at(&path)
                            .iter()
                            .any(|node| node.is_workspace_inheritable())
                    })
                    .collect()
            }
            InheritedItem::Lints => return,
        };
        for name in candidates {
            if defined.contains(&name) {
                continue;
            }
            result.add_element(
                LookupElement::create(format!("{name}.{WORKSPACE_KEY}"))
                    .with_tail_text(" = true", true)
                    .with_insert_handler(
                        |context: &mut InsertionContext<'_>, _: &LookupElement| {
                            insert_key_value_tail(context, "true");
                        },
                    ),
            );
        }
    }
}
