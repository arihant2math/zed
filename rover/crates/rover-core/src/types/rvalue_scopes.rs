//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/RvalueScopes.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsDotExpr, RsExpr, RsIndexExpr, RsUnaryExpr};
use rustc_hash::FxHashMap;

use crate::psi::element::{AnyRsElement, FromPsiNode, PsiNode};
use crate::psi::ext::{PsiElementPsiNodeExt, RsExprRsUnaryExprExt, RsIndexExprExt, UnaryOperator};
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
        if let Some(Some(scope)) = self.map.get(&expr_element(expr)) {
            return Some(scope.clone());
        }

        let mut id = Scope::Node(expr_element(expr));
        while let Some(parent) = region_scope_tree.get_enclosing_scope(&id) {
            if matches!(parent, Scope::Destruction(_)) {
                return Some(parent);
            }
            id = parent;
        }
        None
    }

    /// Associates a sub-expression with an extended lifetime.
    pub fn record_rvalue_scope(&mut self, element: AnyRsElement, lifetime: Option<Scope>) {
        if let Some(lifetime) = &lifetime {
            debug_assert!(element != lifetime.element());
        }
        self.map.insert(element, lifetime);
    }
}

fn expr_element(expr: &PsiNode<RsExpr>) -> AnyRsElement {
    AnyRsElement::from_psi_node(expr.upcast()).expect("invariant: every expression is an RsElement")
}

pub fn resolve_rvalue_scopes(db: &RoverDb, scope_tree: &ScopeTree) -> RvalueScopes {
    let mut rvalue_scopes = RvalueScopes::new();
    for (expr, candidate) in &scope_tree.rvalue_candidates {
        record_rvalue_scope_rec(db, &mut rvalue_scopes, expr, candidate.lifetime.clone());
    }
    rvalue_scopes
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
    let mut expr = expr.clone();
    loop {
        // Give all the expressions matching `ET` the extended temporary lifetime, not just the
        // innermost rvalue, because if `*rvalue()` has to be compiled into a temporary, the
        // temporary scope of the outer expression is requested.
        rvalue_scopes.record_rvalue_scope(expr_element(&expr), lifetime.clone());

        let next = if let Some(index_expr) = expr.cast::<RsIndexExpr>() {
            Some(index_expr.container_expr(db))
        } else if let Some(unary_expr) = expr.cast::<RsUnaryExpr>() {
            if REF_AND_DEREF_OPS.contains(&unary_expr.operator_type(db)) {
                unary_expr.expr(db)
            } else {
                None
            }
        } else if let Some(dot_expr) = expr.cast::<RsDotExpr>() {
            if dot_expr.syntax_node(db).field_lookup().is_some() {
                dot_expr.expr(db)
            } else {
                None
            }
        } else {
            None
        };
        match next {
            Some(next) => expr = next,
            None => return,
        }
    }
}

const REF_AND_DEREF_OPS: [UnaryOperator; 3] = [
    UnaryOperator::Ref,
    UnaryOperator::RefMut,
    UnaryOperator::Deref,
];
