//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLabelReferenceOwner.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsBreakExpr, RsContExpr, RsLabel};
use rover_syntax::red::SyntaxToken;

use crate::psi::element::{PsiNode, RsElement};

/// `break` or `continue`, which can refer to a label.
pub trait RsLabelReferenceOwner: RsElement {
    /// The `break` keyword of a break expression, `continue` of a continue expression.
    fn operator(&self, db: &RoverDb) -> SyntaxToken;

    fn label(&self, db: &RoverDb) -> Option<PsiNode<RsLabel>>;
}

any_rs_enum! {
    $ dispatch_label_reference_owner;
    /// An IntelliJ-Rust `RsLabelReferenceOwner`.
    AnyRsLabelReferenceOwner {
        ContExpr(RsContExpr) = CONT_EXPR,
        BreakExpr(RsBreakExpr) = BREAK_EXPR,
    }
}

impl RsLabelReferenceOwner for AnyRsLabelReferenceOwner {
    fn operator(&self, db: &RoverDb) -> SyntaxToken {
        dispatch_label_reference_owner!(self, |it| it.operator(db))
    }

    fn label(&self, db: &RoverDb) -> Option<PsiNode<RsLabel>> {
        dispatch_label_reference_owner!(self, |it| it.label(db))
    }
}
