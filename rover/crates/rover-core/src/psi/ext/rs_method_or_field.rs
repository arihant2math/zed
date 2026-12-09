//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsMethodOrField.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsDotExpr, RsExpr, RsFieldLookup, RsMethodCall};

use crate::psi::element::PsiNode;
use crate::psi::ext::{RsMandatoryReferenceElement, RsReferenceElement, RsReferenceElementBase};
use crate::resolve::ref_::RsReference;

/// A method call or a field lookup after a dot.
pub trait RsMethodOrField: RsMandatoryReferenceElement {}

any_rs_enum! {
    $ dispatch_method_or_field;
    /// An IntelliJ-Rust `RsMethodOrField`.
    AnyRsMethodOrField {
        FieldLookup(RsFieldLookup) = FIELD_LOOKUP,
        MethodCall(RsMethodCall) = METHOD_CALL,
    }
}

impl RsMethodOrField for PsiNode<RsFieldLookup> {}

impl RsMethodOrField for PsiNode<RsMethodCall> {}

impl RsReferenceElementBase for AnyRsMethodOrField {
    fn reference_name_element(&self, db: &RoverDb) -> Option<rover_syntax::red::SyntaxToken> {
        dispatch_method_or_field!(self, |it| it.reference_name_element(db))
    }

    fn reference_name(&self, db: &RoverDb) -> Option<smol_str::SmolStr> {
        dispatch_method_or_field!(self, |it| it.reference_name(db))
    }
}

impl RsReferenceElement for AnyRsMethodOrField {
    type Reference = dyn RsReference;

    fn reference(&self, db: &RoverDb) -> Option<Box<dyn RsReference>> {
        match self {
            AnyRsMethodOrField::FieldLookup(it) => {
                it.reference(db).map(|it| it as Box<dyn RsReference>)
            }
            AnyRsMethodOrField::MethodCall(it) => {
                it.reference(db).map(|it| it as Box<dyn RsReference>)
            }
        }
    }
}

impl RsMandatoryReferenceElement for AnyRsMethodOrField {}

impl RsMethodOrField for AnyRsMethodOrField {}

pub trait RsMethodOrFieldExt: RsMethodOrField {
    /// The dot expression the method call or field lookup belongs to.
    fn parent_dot_expr(&self, db: &RoverDb) -> PsiNode<RsDotExpr>;

    /// The expression before the dot.
    fn receiver(&self, db: &RoverDb) -> PsiNode<RsExpr>;
}

impl<T: RsMethodOrField + ?Sized> RsMethodOrFieldExt for T {
    fn parent_dot_expr(&self, db: &RoverDb) -> PsiNode<RsDotExpr> {
        self.parent(db)
            .and_then(|parent| parent.cast())
            .expect("invariant: a method call or field lookup is a child of a dot expression")
    }

    fn receiver(&self, db: &RoverDb) -> PsiNode<RsExpr> {
        self.parent_dot_expr(db)
            .expr(db)
            .expect("invariant: a dot expression has a receiver")
    }
}
