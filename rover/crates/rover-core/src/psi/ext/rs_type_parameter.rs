//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsTypeParameter.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsPolybound, RsTypeParameter};

use crate::psi::element::PsiNode;
use crate::psi::ext::AnyRsGenericDeclaration;

pub trait RsTypeParameterExt {
    /// The declaration the parameter belongs to.
    fn owner(&self, db: &RoverDb) -> Option<AnyRsGenericDeclaration>;

    /// The bounds of the parameter and of the where predicates for it.
    fn bounds(&self, db: &RoverDb) -> Vec<PsiNode<RsPolybound>>;

    /// Whether the parameter has no `?Sized` bound.
    fn is_sized(&self, db: &RoverDb) -> bool;
}

impl RsTypeParameterExt for PsiNode<RsTypeParameter> {
    fn owner(&self, db: &RoverDb) -> Option<AnyRsGenericDeclaration> {
        todo!()
    }

    fn bounds(&self, db: &RoverDb) -> Vec<PsiNode<RsPolybound>> {
        todo!()
    }

    fn is_sized(&self, db: &RoverDb) -> bool {
        todo!()
    }
}
