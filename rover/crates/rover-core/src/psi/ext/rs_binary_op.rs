//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsBinaryOp.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsBinaryOp;
use rover_syntax::red::SyntaxToken;
use rover_syntax::token_type::RS_BINARY_OPS;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{
    PsiElementPsiNodeExt, RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase,
};
use crate::resolve::ref_::{RsBinaryOpReferenceImpl, RsReference};

impl RsReferenceElementBase for PsiNode<RsBinaryOp> {
    /// The operator token.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        Some(self.operator(db))
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        Some(SmolStr::new(self.operator(db).text()))
    }
}

impl RsReferenceElement for PsiNode<RsBinaryOp> {
    type Reference = dyn RsReference;

    /// The reference to the operator trait method.
    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsBinaryOpReferenceImpl::new(self.clone())))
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
        self.syntax(db)
            .children_with_tokens()
            .find_map(|child| {
                child
                    .into_token()
                    .filter(|token| RS_BINARY_OPS.contains(token.kind()))
            })
            .expect("invariant: guaranteed to be not-null by parser")
    }

    fn op(&self, db: &RoverDb) -> SmolStr {
        match self.green_stub(db) {
            Some(stub) => stub.op.clone(),
            None => SmolStr::new(self.operator(db).text()),
        }
    }

    fn is_lazy(&self, db: &RoverDb) -> bool {
        let operator = self.syntax_node(db);
        operator.andand().is_some() || operator.oror().is_some()
    }
}
