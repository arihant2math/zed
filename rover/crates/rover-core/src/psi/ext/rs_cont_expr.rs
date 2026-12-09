//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsContExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsContExpr, RsLabel};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::psi::ext::RsLabelReferenceOwner;

impl RsLabelReferenceOwner for PsiNode<RsContExpr> {
    /// The `continue` keyword.
    fn operator(&self, db: &RoverDb) -> SyntaxToken {
        self.syntax_node(db)
            .continue_()
            .expect("invariant: a continue expression has the keyword")
    }

    fn label(&self, db: &RoverDb) -> Option<PsiNode<RsLabel>> {
        self.syntax_node(db).label().map(PsiNode::new)
    }
}
