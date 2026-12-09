//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/utils/evaluation/Utils.kt

use std::fmt;
use std::rc::Rc;

use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPathExpr;

use crate::psi::element::{AnyRsElement, PsiNode};
use crate::psi::ext::RsReferenceElement;
use crate::resolve::ref_::rs_reference::RsReference;
use crate::types::infer::type_inference::RsInferenceData;
use crate::types::infer::RsInferenceContext;

type ResolverFn<'a> = dyn Fn(&RoverDb, &PsiNode<RsPathExpr>) -> Option<AnyRsElement> + 'a;

/// Resolves the path expressions met during constant expression building, e.g. `N` in `[0; N]`.
#[derive(Clone)]
pub struct PathExprResolver<'a> {
    resolver: Rc<ResolverFn<'a>>,
}

impl<'a> PathExprResolver<'a> {
    pub fn new(
        resolver: impl Fn(&RoverDb, &PsiNode<RsPathExpr>) -> Option<AnyRsElement> + 'a,
    ) -> PathExprResolver<'a> {
        PathExprResolver {
            resolver: Rc::new(resolver),
        }
    }

    /// Resolves path expressions with the inference results of `ctx` instead of the path
    /// references, so that it can be used during type inference.
    pub fn from_context(ctx: &'a RsInferenceContext<'_>) -> PathExprResolver<'a> {
        PathExprResolver::new(move |_, expr| {
            let mut resolved = ctx.get_resolved_path(expr);
            if resolved.len() == 1 {
                resolved.pop().map(|it| it.element())
            } else {
                None
            }
        })
    }

    pub fn invoke(&self, db: &RoverDb, expr: &PsiNode<RsPathExpr>) -> Option<AnyRsElement> {
        (self.resolver)(db, expr)
    }
}

impl Default for PathExprResolver<'_> {
    /// Resolves path expressions via their path references.
    fn default() -> Self {
        PathExprResolver::new(|db, expr| expr.path(db)?.reference(db)?.resolve(db))
    }
}

impl fmt::Debug for PathExprResolver<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PathExprResolver").finish_non_exhaustive()
    }
}
