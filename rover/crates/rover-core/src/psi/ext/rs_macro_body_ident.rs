//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacroBodyIdent.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMacroBodyIdent;
use rover_syntax::literal::unescape_identifier;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::{RsMacroBodyReferenceDelegateImpl, RsReference};

impl RsReferenceElementBase for PsiNode<RsMacroBodyIdent> {
    /// The identifier token.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.syntax_node(db).identifier()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        let name_element = self.reference_name_element(db)?;
        Some(SmolStr::new(unescape_identifier(name_element.text())))
    }
}

impl RsReferenceElement for PsiNode<RsMacroBodyIdent> {
    type Reference = dyn RsReference;

    /// A reference that delegates to the references of the macro expansion.
    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsMacroBodyReferenceDelegateImpl::new(
            self.upcast(),
        )))
    }
}
