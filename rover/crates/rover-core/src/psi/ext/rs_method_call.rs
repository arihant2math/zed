//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMethodCall.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::RsMethodCall;
use rover_syntax::literal::unescape_identifier;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::{RsMethodCallReferenceImpl, RsReference};

impl RsReferenceElementBase for PsiNode<RsMethodCall> {
    /// The method name identifier.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        self.syntax_node(db).identifier()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        let name_element = self.reference_name_element(db)?;
        Some(SmolStr::new(unescape_identifier(name_element.text())))
    }
}

impl RsReferenceElement for PsiNode<RsMethodCall> {
    type Reference = dyn RsReference;

    fn reference(&self, _db: &RoverDb) -> Option<Box<dyn RsReference>> {
        Some(Box::new(RsMethodCallReferenceImpl::new(self.clone())))
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsMethodCall> {}

pub trait RsMethodCallExt {
    /// The range of the method name and the generic arguments.
    fn text_range_without_value_arguments(&self, db: &RoverDb) -> TextRange;
}

impl RsMethodCallExt for PsiNode<RsMethodCall> {
    fn text_range_without_value_arguments(&self, db: &RoverDb) -> TextRange {
        let call = self.syntax_node(db);
        let end = match call.type_argument_list() {
            Some(type_arguments) => type_arguments.syntax().text_range().end(),
            None => match call.identifier() {
                Some(identifier) => identifier.text_range().end(),
                None => self.text_range().end(),
            },
        };
        TextRange::new(self.text_range().start(), end)
    }
}
