//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/psi/ext/RsLifetimeParameter.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsLifetime, RsLifetimeParamBounds, RsLifetimeParameter};

use crate::psi::element::{FromPsiNode, PsiNode};
use crate::psi::ext::{AnyRsGenericDeclaration, RsGenericDeclarationExt, RsReferenceElement};

pub trait RsLifetimeParameterExt {
    /// The bounds of the parameter and of where predicates for it.
    fn bounds(&self, db: &RoverDb) -> Vec<PsiNode<RsLifetime>>;
}

impl RsLifetimeParameterExt for PsiNode<RsLifetimeParameter> {
    fn bounds(&self, db: &RoverDb) -> Vec<PsiNode<RsLifetime>> {
        let owner = self
            .parent(db)
            .and_then(|list| list.parent(db))
            .and_then(AnyRsGenericDeclaration::from_psi_node);
        let where_bounds = owner
            .iter()
            .flat_map(|owner| owner.where_preds(db))
            .filter(|pred| {
                pred.lifetime(db)
                    .and_then(|lifetime| lifetime.reference(db))
                    .and_then(|reference| reference.resolve(db))
                    .is_some_and(|resolved| resolved.node_key() == self.node_key())
            })
            .flat_map(|pred| bound_lifetimes(pred.syntax_node(db).lifetime_param_bounds()));
        bound_lifetimes(self.syntax_node(db).lifetime_param_bounds())
            .chain(where_bounds)
            .collect()
    }
}

fn bound_lifetimes(
    bounds: Option<RsLifetimeParamBounds>,
) -> impl Iterator<Item = PsiNode<RsLifetime>> {
    bounds
        .into_iter()
        .flat_map(|bounds| bounds.lifetime_list())
        .map(PsiNode::new)
}
