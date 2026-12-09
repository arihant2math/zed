//! Ported from intellij-rust: src/main/kotlin/org/rust/toml/intentions/SimplifyDependencySpecificationIntention.kt

use rover_base::bundle::RsBundle;
use rover_db::RoverDb;
use rover_ide::framework::action::ActionContext;
use rover_ide::framework::editor::Editor;
use rover_ide::intentions::RsElementBaseIntentionAction;
use rover_syntax::red::SyntaxToken;
use rover_syntax::toml_syntax::{TomlInlineTable, TomlValue};

use super::rs_toml_element_base_intention_action::RsTomlElementBaseIntentionAction;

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
        todo!()
    }
}

impl RsTomlElementBaseIntentionAction for SimplifyDependencySpecificationIntention {
    fn find_applicable_context_internal(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SimplifyDependencySpecificationIntentionContext> {
        todo!()
    }
}
