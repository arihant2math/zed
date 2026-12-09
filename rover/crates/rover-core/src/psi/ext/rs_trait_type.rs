//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTraitType.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsTraitType;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;
use crate::psi::ext::PsiElementPsiNodeExt;

pub trait RsTraitTypeExt {
    /// `impl Trait` rather than `dyn Trait`.
    fn is_impl(&self, db: &RoverDb) -> bool;

    /// The `dyn` keyword.
    fn dyn_(&self, db: &RoverDb) -> Option<SyntaxToken>;
}

impl RsTraitTypeExt for PsiNode<RsTraitType> {
    fn is_impl(&self, db: &RoverDb) -> bool {
        match self.green_stub(db) {
            Some(stub) => stub.is_impl,
            None => self.syntax_node(db).impl_().is_some(),
        }
    }

    fn dyn_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::DYN.raw())
    }
}
