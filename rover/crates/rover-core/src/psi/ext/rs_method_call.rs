//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMethodCall.kt

use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMethodCall;
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsReference;

impl RsReferenceElementBase for PsiNode<RsMethodCall> {
    /// The method name identifier.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

impl RsReferenceElement for PsiNode<RsMethodCall> {
    type Reference = dyn RsReference;

    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsReference>> {
        todo!()
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsMethodCall> {}

pub trait RsMethodCallExt {
    /// The range of the method name and the generic arguments.
    fn text_range_without_value_arguments(&self, db: &RoverDb) -> TextRange;
}

impl RsMethodCallExt for PsiNode<RsMethodCall> {
    fn text_range_without_value_arguments(&self, db: &RoverDb) -> TextRange {
        todo!()
    }
}
