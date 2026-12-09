//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsBinaryOp.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsBinaryOp;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsReference;

impl RsReferenceElementBase for PsiNode<RsBinaryOp> {
    /// The operator token.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        Some(self.operator(db))
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

impl RsReferenceElement for PsiNode<RsBinaryOp> {
    type Reference = dyn RsReference;

    /// The reference to the operator trait method.
    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsReference>> {
        todo!()
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsBinaryOp> {}

pub trait RsBinaryOpExt {
    /// The operator token, guaranteed by the parser.
    fn operator(&self, db: &RoverDb) -> SyntaxToken;

    /// The operator text, from the stub when available.
    fn op(&self, db: &RoverDb) -> SmolStr;

    /// Whether the operator is `&&` or `||`.
    fn is_lazy(&self, db: &RoverDb) -> bool;
}

impl RsBinaryOpExt for PsiNode<RsBinaryOp> {
    fn operator(&self, db: &RoverDb) -> SyntaxToken {
        todo!()
    }

    fn op(&self, db: &RoverDb) -> SmolStr {
        todo!()
    }

    fn is_lazy(&self, db: &RoverDb) -> bool {
        todo!()
    }
}
