//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPatRange.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPatConst, RsPatRange};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::PsiNode;

pub trait RsPatRangeExt {
    /// `a..=b` or `a...b`
    fn is_inclusive(&self, db: &RoverDb) -> bool;

    /// `a..b`
    fn is_exclusive(&self, db: &RoverDb) -> bool;

    /// The `..`, `...` or `..=` token.
    fn op(&self, db: &RoverDb) -> Option<SyntaxToken>;

    /// The bound before the operator.
    fn start(&self, db: &RoverDb) -> Option<PsiNode<RsPatConst>>;

    /// The bound after the operator.
    fn end(&self, db: &RoverDb) -> Option<PsiNode<RsPatConst>>;
}

impl RsPatRangeExt for PsiNode<RsPatRange> {
    fn is_inclusive(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn is_exclusive(&self, db: &RoverDb) -> bool {
        todo!()
    }

    fn op(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn start(&self, db: &RoverDb) -> Option<PsiNode<RsPatConst>> {
        todo!()
    }

    fn end(&self, db: &RoverDb) -> Option<PsiNode<RsPatConst>> {
        todo!()
    }
}
