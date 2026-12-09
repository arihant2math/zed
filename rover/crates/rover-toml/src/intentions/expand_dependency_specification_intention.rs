//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/intentions/ExpandDependencySpecificationIntention.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_ide::framework::action::ActionContext;
use rover_ide::framework::editor::Editor;
use rover_ide::intentions::RsElementBaseIntentionAction;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::toml_syntax::{
    TomlHeaderOwner, TomlKeyValue, TomlLiteralKind, TomlPsiFactory, TomlTable, TomlValue,
};

use super::rs_toml_element_base_intention_action::RsTomlElementBaseIntentionAction;
use crate::toml::util::{UtilFileIdExt, UtilTomlTableHeaderExt};

/// Turns a dependency given by its version, `foo = "1.0"`, into the table form
/// `foo = { version = "1.0" }`.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExpandDependencySpecificationIntention;

impl RsElementBaseIntentionAction for ExpandDependencySpecificationIntention {
    type Ctx = TomlKeyValue;

    fn text(&self) -> String {
        RsBundle::message("intention.name.expand.dependency.specification", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<TomlKeyValue> {
        self.find_applicable_context_checked(db, editor, element)
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: TomlKeyValue) {
        let crate_name = applicable
            .key()
            .map(|key| key.syntax().text())
            .unwrap_or_default();
        let crate_version = applicable
            .value()
            .map(|value| value.syntax().text())
            .unwrap_or_else(|| "\"\"".to_owned());
        let Some(new_key_value) = TomlPsiFactory::create_key_value(&format!(
            "{crate_name} = {{ version = {crate_version} }}"
        )) else {
            return;
        };
        let Some(parent) = applicable.syntax().parent() else {
            return;
        };
        let new_offset =
            applicable.syntax().text_range().start() + new_key_value.syntax().text_range().len();

        let mut editor = SyntaxEditor::new(parent);
        editor.replace(applicable.syntax().clone(), new_key_value.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot expand dependency specification: {error}");
            return;
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot expand dependency specification: {error}");
            return;
        }
        if let Some(editor) = ctx.editor() {
            editor.move_caret_to_offset(new_offset);
        }
    }
}

impl RsTomlElementBaseIntentionAction for ExpandDependencySpecificationIntention {
    fn find_applicable_context_internal(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<TomlKeyValue> {
        if !editor.file_id().is_cargo_toml(db) {
            return None;
        }

        let key_value = element.parent_ancestors().find_map(TomlKeyValue::cast)?;
        let table = TomlTable::cast(key_value.syntax().parent()?)?;
        if !table.header()?.is_dependency_list_header() {
            return None;
        }

        match key_value.value()? {
            TomlValue::Literal(literal)
                if matches!(literal.kind(), Some(TomlLiteralKind::String(_))) =>
            {
                Some(key_value)
            }
            _ => None,
        }
    }
}
