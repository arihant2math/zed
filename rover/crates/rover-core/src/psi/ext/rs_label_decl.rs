//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLabelDecl.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLabelDecl;

use crate::psi::element::{FromPsiNode, PsiNode};
use crate::psi::ext::AnyRsLabeledExpression;

pub trait RsLabelDeclExt {
    /// The labeled expression, guaranteed by the grammar.
    fn owner(&self, db: &RoverDb) -> AnyRsLabeledExpression;
}

impl RsLabelDeclExt for PsiNode<RsLabelDecl> {
    fn owner(&self, db: &RoverDb) -> AnyRsLabeledExpression {
        self.parent(db)
            .and_then(AnyRsLabeledExpression::from_psi_node)
            .expect("invariant: a label declaration is a child of a labeled expression")
    }
}
