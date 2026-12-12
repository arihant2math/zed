//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMacroReference.kt

use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMacroReference;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::{RsMacroReferenceImpl, RsReference};

impl RsReferenceElementBase for PsiNode<RsMacroReference> {
    /// The meta variable identifier.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.syntax_node(db)
            .meta_var_identifier()?
            .syntax()
            .first_token()
    }

    /// The text of the meta variable identifier, without unescaping.
    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        let name_element = self.reference_name_element(db)?;
        Some(SmolStr::new(name_element.text()))
    }
}

impl RsReferenceElement for PsiNode<RsMacroReference> {
    type Reference = dyn RsReference;

    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsMacroReferenceImpl::new(self.clone())))
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsMacroReference> {}
