//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsFieldLookup.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFieldLookup;
use rover_syntax::literal::unescape_identifier;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::{RsFieldLookupReferenceImpl, RsReference};

impl RsReferenceElementBase for PsiNode<RsFieldLookup> {
    /// The field name identifier or integer literal.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        let lookup = self.syntax_node(db);
        lookup.identifier().or_else(|| lookup.integer_literal())
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        let name_element = self.reference_name_element(db)?;
        Some(SmolStr::new(unescape_identifier(name_element.text())))
    }
}

impl RsReferenceElement for PsiNode<RsFieldLookup> {
    type Reference = dyn RsReference;

    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsFieldLookupReferenceImpl::new(self.clone())))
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
