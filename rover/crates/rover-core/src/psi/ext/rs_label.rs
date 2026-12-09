//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLabel.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsLabel;
use rover_syntax::literal::unescape_identifier;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsReference;
use crate::resolve::ref_::rs_label_reference_impl::RsLabelReferenceImpl;

impl RsReferenceElementBase for PsiNode<RsLabel> {
    /// The quote identifier of the label.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.syntax_node(db).quote_identifier()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        let element = self.reference_name_element(db)?;
        Some(SmolStr::new(unescape_identifier(element.text())))
    }
}

impl RsReferenceElement for PsiNode<RsLabel> {
    type Reference = dyn RsReference;

    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsLabelReferenceImpl::new(self.clone())))
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsLabel> {}
