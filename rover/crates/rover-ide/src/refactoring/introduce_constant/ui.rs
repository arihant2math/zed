//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/introduceConstant/ui.kt

use rover_core::psi::element::{PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

use crate::framework::refactoring::RefactoringContext;
pub use crate::framework::refactoring::ExtractConstantUi;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InsertionCandidate {
    pub context: PsiNode<RsNode>,
    pub parent: PsiNode<RsNode>,
    pub anchor: PsiNode<RsNode>,
}

impl InsertionCandidate {
    pub fn new(
        context: PsiNode<RsNode>,
        parent: PsiNode<RsNode>,
        anchor: PsiNode<RsNode>,
    ) -> InsertionCandidate {
        InsertionCandidate {
            context,
            parent,
            anchor,
        }
    }

    pub fn description(&self, db: &RoverDb) -> String {
        todo!()
    }
}

/// Lets the user choose where to insert the constant introduced for `expr`; `None` if the user
/// cancels.
pub fn show_insertion_chooser(
    ctx: &mut RefactoringContext<'_>,
    expr: &PsiNode<RsExpr>,
) -> Option<InsertionCandidate> {
    todo!()
}

fn find_insertion_candidates(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Vec<InsertionCandidate> {
    todo!()
}
