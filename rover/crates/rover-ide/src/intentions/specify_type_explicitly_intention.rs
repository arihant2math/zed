//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/SpecifyTypeExplicitlyIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLetDecl;
use rover_syntax::red::SyntaxToken;

use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;
use crate::utils::PsiInsertionPlace;

/// Adds the inferred type to a `let` declaration without one.
#[derive(Debug, Clone, Copy, Default)]
pub struct SpecifyTypeExplicitlyIntention;

pub struct SpecifyTypeExplicitlyIntentionContext {
    pub type_: Ty,
    pub let_decl: PsiNode<RsLetDecl>,
    pub place: PsiInsertionPlace,
}

impl RsElementBaseIntentionAction for SpecifyTypeExplicitlyIntention {
    type Ctx = SpecifyTypeExplicitlyIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.specify.type.explicitly", &[])
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.specify.type.explicitly", &[])
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<SpecifyTypeExplicitlyIntentionContext> {
        todo!()
    }

    fn invoke(
        &self,
        ctx: &mut ActionContext<'_>,
        applicable: SpecifyTypeExplicitlyIntentionContext,
    ) {
        todo!()
    }
}
