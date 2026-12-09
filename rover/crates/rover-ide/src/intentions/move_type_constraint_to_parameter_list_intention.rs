//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/MoveTypeConstraintToParameterListIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsConstParameter, RsLifetimeParameter, RsTypeParameter, RsWhereClause,
};
use rover_syntax::red::SyntaxToken;

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Moves the bounds of a `where` clause to the generic parameters they constrain.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveTypeConstraintToParameterListIntention;

impl RsElementBaseIntentionAction for MoveTypeConstraintToParameterListIntention {
    type Ctx = PsiNode<RsWhereClause>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.move.type.constraint.to.parameter.list", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn attribute_macro_handling_strategy(&self) -> InvokeInside {
        InvokeInside::MacroCall
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<PsiNode<RsWhereClause>> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsWhereClause>) {
        todo!()
    }
}

impl MoveTypeConstraintToParameterListIntention {
    /// `T: Bound1+Bound2=Default`, with duplicate bounds removed.
    fn type_parameter_text(db: &RoverDb, param: &PsiNode<RsTypeParameter>) -> String {
        todo!()
    }

    /// `'a: 'b+'c`, with duplicate bounds removed.
    fn lifetime_parameter_text(db: &RoverDb, param: &PsiNode<RsLifetimeParameter>) -> String {
        todo!()
    }

    /// `const N: Type`.
    fn const_parameter_text(db: &RoverDb, param: &PsiNode<RsConstParameter>) -> String {
        todo!()
    }
}
