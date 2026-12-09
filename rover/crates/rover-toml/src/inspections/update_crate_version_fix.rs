//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/inspections/UpdateCrateVersionFix.kt

use rover_base::bundle::RsBundle;
use rover_ide::framework::action::{ActionContext, LocalQuickFix};
use rover_syntax::ast_traits::AstNode;
use rover_syntax::syntax_editor::SyntaxEditor;
use rover_syntax::toml_syntax::{TomlPsiFactory, TomlValue};

/// Replaces the version requirement of a dependency with `version`.
#[derive(Debug, Clone)]
pub struct UpdateCrateVersionFix {
    version_element: TomlValue,
    version: String,
}

impl UpdateCrateVersionFix {
    pub fn new(version_element: TomlValue, version: String) -> UpdateCrateVersionFix {
        UpdateCrateVersionFix {
            version_element,
            version,
        }
    }

    pub fn version_element(&self) -> &TomlValue {
        &self.version_element
    }

    pub fn version(&self) -> &str {
        &self.version
    }
}

impl LocalQuickFix for UpdateCrateVersionFix {
    fn name(&self) -> String {
        RsBundle::message("intention.name.update.version.to", &[&self.version])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.update.dependency.version", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        let Some(new_value) = TomlPsiFactory::create_literal(&format!("\"{}\"", self.version))
        else {
            tracing::error!("cannot create a literal from version `{}`", self.version);
            return;
        };
        let old = self.version_element.syntax().clone();
        let mut editor = SyntaxEditor::new(old.clone());
        editor.replace(old, new_value.syntax().clone());
        if let Err(error) = ctx.add_syntax_edit(editor) {
            tracing::error!("cannot update the crate version: {error}");
        }
    }
}
