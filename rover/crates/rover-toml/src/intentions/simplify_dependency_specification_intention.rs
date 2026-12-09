//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/intentions/SimplifyDependencySpecificationIntention.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_ide::framework::action::ActionContext;
use rover_ide::framework::editor::Editor;
use rover_ide::intentions::RsElementBaseIntentionAction;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::red::SyntaxToken;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::toml_syntax::{
    TomlHeaderOwner, TomlInlineTable, TomlKeyValue, TomlKeyValueOwner, TomlTable, TomlValue,
};

use super::rs_toml_element_base_intention_action::RsTomlElementBaseIntentionAction;
use crate::toml::util::{UtilFileIdExt, UtilTomlTableHeaderExt};

/// Turns a dependency table that only has a version, `foo = { version = "1.0" }`, into the short
/// form `foo = "1.0"`.
#[derive(Debug, Clone, Copy, Default)]
pub struct SimplifyDependencySpecificationIntention;

#[derive(Debug, Clone)]
pub struct SimplifyDependencySpecificationIntentionContext {
    pub value: TomlInlineTable,
    pub version: TomlValue,
}

impl RsElementBaseIntentionAction for SimplifyDependencySpecificationIntention {
    type Ctx = SimplifyDependencySpecificationIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.simplify.dependency.specification", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SimplifyDependencySpecificationIntentionContext> {
        self.find_applicable_context_checked(db, editor, element)
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: SimplifyDependencySpecificationIntentionContext,
    ) {
        let SimplifyDependencySpecificationIntentionContext { value, version } = applicable;
        let Some(parent) = value.syntax().parent() else {
            return;
        };
        let new_offset = value.syntax().text_range().start() + version.syntax().text_range().len();

        let mut editor = SyntaxEditor::new(parent);
        editor.replace(value.syntax().clone(), version.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot simplify dependency specification: {error}");
            return;
        }
        if let Err(error) = ctx.commit() {
            tracing::error!("cannot simplify dependency specification: {error}");
            return;
        }
        if let Some(editor) = ctx.editor() {
            editor.move_caret_to_offset(new_offset);
        }
    }
}

impl RsTomlElementBaseIntentionAction for SimplifyDependencySpecificationIntention {
    fn find_applicable_context_internal(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SimplifyDependencySpecificationIntentionContext> {
        if !editor.file_id().is_cargo_toml(db) {
            return None;
        }

        let dependency = element.parent_ancestors().find_map(|ancestor| {
            let key_value = TomlKeyValue::cast(ancestor)?;
            let table = TomlTable::cast(key_value.syntax().parent()?)?;
            table
                .header()?
                .is_dependency_list_header()
                .then_some(key_value)
        })?;

        let TomlValue::InlineTable(value) = dependency.value()? else {
            return None;
        };
        let mut entries = value.entries();
        let entry = entries.next()?;
        if entries.next().is_some() {
            return None;
        }
        let mut segments = entry.key()?.segments();
        let segment = segments.next()?;
        if segments.next().is_some() || segment.syntax().text() != "version" {
            return None;
        }
        let version = entry.value()?;

        Some(SimplifyDependencySpecificationIntentionContext { value, version })
    }
}
