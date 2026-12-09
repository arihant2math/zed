//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/intentions/ExpandDependencySpecificationIntention.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_ide::framework::action::ActionContext;
use rover_ide::framework::editor::Editor;
use rover_ide::intentions::RsElementBaseIntentionAction;
use rover_syntax::red::SyntaxToken;
use rover_syntax::toml_syntax::TomlKeyValue;

use super::rs_toml_element_base_intention_action::RsTomlElementBaseIntentionAction;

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
        todo!()
    }
}

impl RsTomlElementBaseIntentionAction for ExpandDependencySpecificationIntention {
    fn find_applicable_context_internal(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<TomlKeyValue> {
        todo!()
    }
}
