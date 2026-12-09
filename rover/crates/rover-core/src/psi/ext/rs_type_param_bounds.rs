//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeParamBounds.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::support;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsTypeParamBounds;
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;

pub trait RsTypeParamBoundsExt {
    /// The `dyn` keyword.
    fn dyn_(&self, db: &RoverDb) -> Option<SyntaxToken>;
}

impl RsTypeParamBoundsExt for PsiNode<RsTypeParamBounds> {
    fn dyn_(&self, db: &RoverDb) -> Option<SyntaxToken> {
        support::token(&self.syntax(db), SyntaxKind::DYN.raw())
    }
}
