//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsPatFieldFull.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPatFieldFull, RsPatStruct};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::{PsiElement, PsiNode};
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsReference;

impl RsReferenceElementBase for PsiNode<RsPatFieldFull> {
    /// The field name identifier or integer literal.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

impl RsReferenceElement for PsiNode<RsPatFieldFull> {
    type Reference = dyn RsReference;

    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsReference>> {
        todo!()
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsPatFieldFull> {}

pub trait RsPatFieldFullExt {
    fn parent_struct_pattern(&self, db: &RoverDb) -> PsiNode<RsPatStruct>;
}

impl RsPatFieldFullExt for PsiNode<RsPatFieldFull> {
    fn parent_struct_pattern(&self, db: &RoverDb) -> PsiNode<RsPatStruct> {
        self.ancestor_strict(db)
            .expect("invariant: a full pattern field is inside a struct pattern")
    }
}
