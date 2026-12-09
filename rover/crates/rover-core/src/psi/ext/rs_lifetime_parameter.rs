//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLifetimeParameter.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsLifetime, RsLifetimeParameter};

use crate::psi::element::PsiNode;

pub trait RsLifetimeParameterExt {
    /// The bounds of the parameter and of where predicates for it.
    fn bounds(&self, db: &RoverDb) -> Vec<PsiNode<RsLifetime>>;
}

impl RsLifetimeParameterExt for PsiNode<RsLifetimeParameter> {
    fn bounds(&self, db: &RoverDb) -> Vec<PsiNode<RsLifetime>> {
        todo!()
    }
}
