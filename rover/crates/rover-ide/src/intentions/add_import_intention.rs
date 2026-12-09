//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddImportIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsQualifiedNamedElement;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPath;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Imports the item a qualified path refers to and shortens all paths to it in the module.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddImportIntention;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct AddImportIntentionContext {
    pub path: PsiNode<RsPath>,
    pub needs_import: bool,
    /// The text of the intention, which mentions the path.
    pub text: String,
}

impl RsElementBaseIntentionAction for AddImportIntention {
    type Ctx = AddImportIntentionContext;

    fn text(&self) -> String {
        String::new()
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.add.import", &[])
    }

    fn text_for(&self, ctx: &AddImportIntentionContext) -> String {
        ctx.text.clone()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddImportIntentionContext> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddImportIntentionContext) {
        todo!()
    }
}

fn shorten(
    ctx: &mut ActionContext<'_>,
    path: &PsiNode<RsPath>,
    target: &AnyRsQualifiedNamedElement,
) {
    todo!()
}

fn find_importable_path(db: &RoverDb, path: &PsiNode<RsPath>) -> Option<PsiNode<RsPath>> {
    todo!()
}

fn generate_use_path(db: &RoverDb, path: &PsiNode<RsPath>) -> String {
    todo!()
}
