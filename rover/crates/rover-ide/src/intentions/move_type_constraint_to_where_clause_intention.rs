//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/MoveTypeConstraintToWhereClauseIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::ext::AnyRsGenericDeclaration;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsTypeParameterList, RsWhereClause};
use rover_syntax::red::{SyntaxNode, SyntaxToken};

use crate::framework::action::{ActionContext, InvokeInside};
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

/// Moves the bounds of generic parameters to a `where` clause.
#[derive(Debug, Clone, Copy, Default)]
pub struct MoveTypeConstraintToWhereClauseIntention;

impl RsElementBaseIntentionAction for MoveTypeConstraintToWhereClauseIntention {
    type Ctx = PsiNode<RsTypeParameterList>;

    fn text(&self) -> String {
        RsBundle::message("intention.name.move.type.constraint.to.where.clause", &[])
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
    ) -> Option<PsiNode<RsTypeParameterList>> {
        todo!()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: PsiNode<RsTypeParameterList>) {
        todo!()
    }
}

/// Adds the predicates of `where_clause` to the `where` clause of `declaration`, creating it if
/// there is none. Returns the resulting `where` clause.
fn add_where_clause(
    ctx: &mut ActionContext<'_>,
    declaration: &AnyRsGenericDeclaration,
    where_clause: &RsWhereClause,
) -> Option<SyntaxNode> {
    todo!()
}
