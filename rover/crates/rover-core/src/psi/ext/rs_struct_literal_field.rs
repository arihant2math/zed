//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsStructLiteralField.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPatBinding, RsStructLiteral, RsStructLiteralField};
use rover_syntax::red::SyntaxToken;
use smol_str::SmolStr;

use crate::psi::element::{FromPsiNode, PsiElement, PsiNode};
use crate::psi::ext::AnyRsFieldDecl;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsReference;

impl RsReferenceElementBase for PsiNode<RsStructLiteralField> {
    /// The field name identifier or integer literal.
    fn reference_name_element(&self, db: &RoverDb) -> Option<SyntaxToken> {
        todo!()
    }

    fn reference_name(&self, db: &RoverDb) -> Option<SmolStr> {
        todo!()
    }
}

impl RsReferenceElement for PsiNode<RsStructLiteralField> {
    type Reference = dyn RsReference;

    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsReference>> {
        todo!()
    }
}

impl RsMandatoryReferenceElement for PsiNode<RsStructLiteralField> {}

pub trait RsStructLiteralFieldExt {
    fn parent_struct_literal(&self, db: &RoverDb) -> PsiNode<RsStructLiteral>;

    /// The only element of type `T` the field resolves to.
    fn resolve_to_element<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T>;

    /// The field declaration the field refers to.
    fn resolve_to_declaration(&self, db: &RoverDb) -> Option<AnyRsFieldDecl> {
        self.resolve_to_element(db)
    }

    /// The binding a shorthand field refers to.
    fn resolve_to_binding(&self, db: &RoverDb) -> Option<PsiNode<RsPatBinding>> {
        self.resolve_to_element(db)
    }

    /// Whether the field is written `S { a }` rather than `S { a: a }`.
    fn is_shorthand(&self, db: &RoverDb) -> bool;
}

impl RsStructLiteralFieldExt for PsiNode<RsStructLiteralField> {
    fn parent_struct_literal(&self, db: &RoverDb) -> PsiNode<RsStructLiteral> {
        self.ancestor_strict(db)
            .expect("invariant: a struct literal field is inside a struct literal")
    }

    fn resolve_to_element<T: FromPsiNode>(&self, db: &RoverDb) -> Option<T> {
        todo!()
    }

    fn is_shorthand(&self, db: &RoverDb) -> bool {
        todo!()
    }
}
