//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/RvalueScopes.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;
use rustc_hash::FxHashMap;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::UnaryOperator;
use crate::types::regions::{Scope, ScopeTree};

/// A mapping from sub-expressions to their _extended_ lifetime as determined by the rules laid
/// out in `rustc_hir_analysis::check::rvalue_scopes`.
#[derive(Debug, Default)]
pub struct RvalueScopes {
    map: FxHashMap<AnyRsElement, Option<Scope>>,
}

impl RvalueScopes {
    pub fn new() -> RvalueScopes {
        RvalueScopes::default()
    }

    /// The scope in which the temporary created by `expr` will be cleaned up.
    pub fn temporary_scope(
        &self,
        region_scope_tree: &ScopeTree,
        expr: &PsiNode<RsExpr>,
    ) -> Option<Scope> {
        todo!()
    }

    /// Associates a sub-expression with an extended lifetime.
    pub fn record_rvalue_scope(&mut self, element: AnyRsElement, lifetime: Option<Scope>) {
        if let Some(lifetime) = &lifetime {
            debug_assert!(element != lifetime.element());
        }
        self.map.insert(element, lifetime);
    }
}

pub fn resolve_rvalue_scopes(db: &RoverDb, scope_tree: &ScopeTree) -> RvalueScopes {
    todo!()
}

/// Applied to an expression `expr` if `expr` -- or something owned or partially owned by `expr`
/// -- is going to be indirectly referenced by a variable in a let statement. In that case, the
/// "temporary lifetime" of `expr` is extended to be the block enclosing the `let` statement.
///
/// More formally, if `expr` matches the grammar `ET`, record the rvalue scope of the matching
/// `<rvalue>` as `block`:
///
/// ```text
///     ET = *ET
///        | ET[...]
///        | ET.f
///        | (ET)
///        | <rvalue>
/// ```
///
/// Note: ET is intended to match "rvalues or places based on rvalues".
fn record_rvalue_scope_rec(
    db: &RoverDb,
    rvalue_scopes: &mut RvalueScopes,
    expr: &PsiNode<RsExpr>,
    lifetime: Option<Scope>,
) {
    todo!()
}

const REF_AND_DEREF_OPS: [UnaryOperator; 3] = [
    UnaryOperator::Ref,
    UnaryOperator::RefMut,
    UnaryOperator::Deref,
];
