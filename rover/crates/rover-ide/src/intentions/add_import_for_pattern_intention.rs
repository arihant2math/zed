//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddImportForPatternIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPatIdent;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::inspections::import::auto_import_fix;
use crate::intentions::RsElementBaseIntentionAction;

/// Imports an unresolved binding of a match arm pattern that is meant to be a path, e.g. an
/// enum variant.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddImportForPatternIntention;

pub struct AddImportForPatternIntentionContext {
    pub pat: PsiNode<RsPatIdent>,
    pub context: auto_import_fix::Context,
}

impl RsElementBaseIntentionAction for AddImportForPatternIntention {
    type Ctx = AddImportForPatternIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.import", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.import.for.path.in.pattern", &[])
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddImportForPatternIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddImportForPatternIntentionContext) {
        todo!()
    }
}
