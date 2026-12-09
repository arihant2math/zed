//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPatTupleStruct.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPat, RsPatRest, RsPatTupleStruct};

use crate::psi::element::PsiNode;

pub trait RsPatTupleStructExt {
    /// The `..` pattern among the element patterns.
    fn pat_rest(&self, db: &RoverDb) -> Option<PsiNode<RsPatRest>>;
}

impl RsPatTupleStructExt for PsiNode<RsPatTupleStruct> {
    fn pat_rest(&self, db: &RoverDb) -> Option<PsiNode<RsPatRest>> {
        self.syntax_node(db).pat_list().find_map(|pat| match pat {
            RsPat::PatRest(rest) => Some(PsiNode::new(rest)),
            _ => None,
        })
    }
}
