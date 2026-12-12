//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacroBodyQuoteIdent.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroBodyQuoteIdent;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::{RsMacroBodyReferenceDelegateImpl, RsReference};

impl RsReferenceElementBase for PsiNode<RsMacroBodyQuoteIdent> {
    /// The quote identifier token.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.syntax_node(db).quote_identifier()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        let name_element = self.reference_name_element(db)?;
        Some(SmolStr::new(name_element.text()))
    }
}

impl RsReferenceElement for PsiNode<RsMacroBodyQuoteIdent> {
    type Reference = dyn RsReference;

    /// A reference that delegates to the references of the macro expansion.
    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsMacroBodyReferenceDelegateImpl::new(
            self.upcast(),
        )))
    }
}
