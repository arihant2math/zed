//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsIndexExpr.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsIndexExpr};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::{RsIndexExprReferenceImpl, RsReference};

impl RsReferenceElementBase for PsiNode<RsIndexExpr> {
    /// None: an index expression refers to the index operator without a name.
    fn reference_name_element(&self, _db: &RoverDb) -> Option<SyntaxToken> {
        None
    }

    fn reference_name(&self, _db: &RoverDb) -> Option<SmolStr> {
        None
    }
}

impl RsReferenceElement for PsiNode<RsIndexExpr> {
    type Reference = dyn RsReference;

    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsIndexExprReferenceImpl::new(self.clone())))
    }
}

pub trait RsIndexExprExt {
    /// The indexed expression, guaranteed by the parser.
    fn container_expr(&self, db: &RoverDb) -> PsiNode<RsExpr>;

    fn index_expr(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>>;
}

impl RsIndexExprExt for PsiNode<RsIndexExpr> {
    fn container_expr(&self, db: &RoverDb) -> PsiNode<RsExpr> {
        self.expr_list(db)
            .into_iter()
            .next()
            .expect("invariant: an index expression has a container expression")
    }

    fn index_expr(&self, db: &RoverDb) -> Option<PsiNode<RsExpr>> {
        self.expr_list(db).into_iter().nth(1)
    }
}
