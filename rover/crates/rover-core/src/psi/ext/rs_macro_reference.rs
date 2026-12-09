//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacroReference.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroReference;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsReference;

impl RsReferenceElementBase for PsiNode<RsMacroReference> {
    /// The meta variable identifier.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    /// The text of the meta variable identifier, without unescaping.
    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

impl RsReferenceElement for PsiNode<RsMacroReference> {
    type Reference = dyn RsReference;

    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsReference>> {
        todo!()
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsMacroReference> {}
