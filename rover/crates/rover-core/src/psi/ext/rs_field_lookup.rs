//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsFieldLookup.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFieldLookup;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsReference;

impl RsReferenceElementBase for PsiNode<RsFieldLookup> {
    /// The field name identifier or integer literal.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

impl RsReferenceElement for PsiNode<RsFieldLookup> {
    type Reference = dyn RsReference;

    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsReference>> {
        todo!()
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsFieldLookup> {}

pub trait RsFieldLookupExt {
    /// Whether the lookup is `.await`.
    fn is_async(&self, db: &RoverDb) -> bool;
}

impl RsFieldLookupExt for PsiNode<RsFieldLookup> {
    fn is_async(&self, db: &RoverDb) -> bool {
        self.text(db) == "await"
    }
}
