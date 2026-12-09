//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsBreakExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBreakExpr, RsLabel};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::psi::ext::RsLabelReferenceOwner;

impl RsLabelReferenceOwner for PsiNode<RsBreakExpr> {
    /// The `break` keyword.
    fn operator(&self, db: &RoverDb) -> SyntaxToken {
        self.syntax_node(db)
            .break_()
            .expect("invariant: a break expression has the keyword")
    }

    fn label(&self, db: &RoverDb) -> Option<PsiNode<RsLabel>> {
        self.syntax_node(db).label().map(PsiNode::new)
    }
}
