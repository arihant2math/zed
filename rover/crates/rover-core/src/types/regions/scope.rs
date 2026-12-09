//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/regions/Scope.kt

use indexmap::IndexMap;
use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsBlock, RsExpr, RsLetDecl, RsMatchArm, RsPat, RsPatBinding, RsSelfParameter, RsStmt,
};
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use crate::psi::element::{AnyRsElement, AnyRsInferenceContextOwner, PsiElement, PsiNode};
use crate::psi::ext::RsInferenceContextOwnerExt;

/// Represents a statically-describable scope that can be used to bound the lifetime/region for
/// values.
///
/// [`Scope::Node`]: Any AST node that has any scope at all has the [`Scope::Node`] scope.
/// Other variants represent special cases not immediately derivable from the abstract syntax tree
/// structure.
///
/// [`Scope::Destruction`] represents the scope of destructors implicitly-attached to `element`
/// that run immediately after the expression for `element` itself. Not every AST node carries a
/// [`Scope::Destruction`], but those that are `terminating_scopes` do; see discussion with
/// [`ScopeTree`].
///
/// [`Scope::Remainder`] represents the scope of user code running immediately after the
/// initializer expression for the indexed statement, until the end of the block.
///
/// So: the following code can be broken down into the scopes beneath:
///
/// ```text
/// let a = f().g( 'b: { let x = d(); let y = d(); x.h(y)  }   ) ;
///
///                                                              +-+ (D12.)
///                                                        +-+       (D11.)
///                                              +---------+         (R10.)
///                                              +-+                  (D9.)
///                                   +----------+                    (M8.)
///                                 +----------------------+          (R7.)
///                                 +-+                               (D6.)
///                      +----------+                                 (M5.)
///                    +-----------------------------------+          (M4.)
///         +--------------------------------------------------+      (M3.)
///         +--+                                                      (M2.)
/// +-----------------------------------------------------------+     (M1.)
///
///  (M1.): Node scope of the whole `let a = ...;` statement.
///  (M2.): Node scope of the `f()` expression.
///  (M3.): Node scope of the `f().g(..)` expression.
///  (M4.): Node scope of the block labeled `'b:`.
///  (M5.): Node scope of the `let x = d();` statement
///  (D6.): Destruction scope for temporaries created during M5.
///  (R7.): Remainder scope for block `'b:`, stmt 0 (let x = ...).
///  (M8.): Node scope of the `let y = d();` statement.
///  (D9.): DestructionScope for temporaries created during M8.
/// (R10.): Remainder scope for block `'b:`, stmt 1 (let y = ...).
/// (D11.): Destruction scope for temporaries and bindings from block `'b:`.
/// (D12.): Destruction scope for temporaries created during M1 (e.g., f()).
/// ```
///
/// Note that while the above picture shows the destruction scopes as following their corresponding
/// node scopes, in the internal data structures of the compiler the destruction scopes are
/// represented as enclosing parents. This is sound because we use the enclosing parent
/// relationship just to ensure that referenced values live long enough; phrased another way, the
/// starting point of each range is not really the important thing in the above picture, but
/// rather the ending point.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Scope {
    Node(AnyRsElement),
    /// Scope of the call-site for a function or closure (outlives the arguments as well as the
    /// body).
    CallSite(AnyRsElement),
    /// Scope of arguments passed to a function or closure (they outlive its body).
    Arguments(AnyRsElement),
    /// Scope of destructors for temporaries of node-id.
    Destruction(AnyRsElement),
    /// Scope of the condition and then block of an if expression.
    /// Used for variables introduced in an if-let expression.
    IfThen(PsiNode<RsBlock>),
    /// Scope following a `let id = expr;` binding in a block.
    Remainder {
        element: PsiNode<RsBlock>,
        let_decl: PsiNode<RsLetDecl>,
    },
}

impl Scope {
    /// Returns an element associated with this scope.
    pub fn element(&self) -> AnyRsElement {
        match self {
            Scope::Node(element)
            | Scope::CallSite(element)
            | Scope::Arguments(element)
            | Scope::Destruction(element) => element.clone(),
            Scope::IfThen(element) | Scope::Remainder { element, .. } => element.clone().into(),
        }
    }
}

pub trait ScopeExt {
    /// Returns the span of this [`Scope`].
    fn span(&self) -> TextRange;
}

impl ScopeExt for Scope {
    fn span(&self) -> TextRange {
        let span = self.element().text_range();
        if let Scope::Remainder { let_decl, .. } = self {
            // Want span for scope starting after the let binding and ending at end of the block;
            // reuse span of block and shift `start` forward to end of indexed stmt.
            let let_span = let_decl.text_range();

            // To avoid issues with macro-generated spans, the span of the let binding must be
            // nested.
            if span.contains_range(let_span) {
                return TextRange::new(let_span.end(), span.end());
            }
        }
        span
    }
}

pub type ScopeDepth = u32;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScopeInfo {
    pub scope: Scope,
    pub depth: ScopeDepth,
}

impl ScopeInfo {
    pub fn new(scope: Scope, depth: ScopeDepth) -> ScopeInfo {
        ScopeInfo { scope, depth }
    }
}

/// The region scope tree encodes information about region relationships.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ScopeTree {
    /// If not empty, this body is the root of this region hierarchy.
    pub root_body: Option<AnyRsElement>,

    /// Maps from a scope to the enclosing scope;
    /// this is usually corresponding to the lexical nesting, though in the case of closures the
    /// parent scope is the innermost conditional expression or repeating block. (Note that the
    /// enclosing scope for the block associated with a closure is the closure itself.)
    parent_map: FxHashMap<Scope, ScopeInfo>,

    /// Maps from a variable or binding to the block in which that variable is declared.
    var_map: FxHashMap<AnyRsElement, Scope>,

    /// Maps from a `element` to the associated destruction scope (if any).
    destruction_scopes: FxHashMap<AnyRsElement, Scope>,

    /// Identifies expressions which, if captured into a temporary, ought to have a temporary whose
    /// lifetime extends to the end of the enclosing *block*, and not the enclosing *statement*.
    /// Expressions that are not present in this table are not rvalue candidates. The set of rvalue
    /// candidates is computed during type check based on a traversal of the AST.
    pub rvalue_candidates: IndexMap<PsiNode<RsExpr>, RvalueCandidateType, FxBuildHasher>,
}

impl ScopeTree {
    pub fn new() -> ScopeTree {
        ScopeTree::default()
    }

    pub fn record_scope_parent(&mut self, child_scope: Scope, parent_info: Option<ScopeInfo>) {
        // Record the destruction scopes for later so we can query them.
        if let Scope::Destruction(element) = &child_scope {
            self.destruction_scopes
                .insert(element.clone(), child_scope.clone());
        }

        if let Some(parent_info) = parent_info {
            let prev = self.parent_map.insert(child_scope, parent_info);
            debug_assert!(prev.is_none(), "scope parent recorded twice");
        }
    }

    pub fn get_destruction_scope(&self, element: &AnyRsElement) -> Option<Scope> {
        self.destruction_scopes.get(element).cloned()
    }

    pub fn record_var_scope_rs_pat_binding(
        &mut self,
        variable: &PsiNode<RsPatBinding>,
        lifetime: Scope,
    ) {
        let variable = AnyRsElement::from(variable.clone());
        debug_assert!(variable != lifetime.element());
        self.var_map.insert(variable, lifetime);
    }

    pub fn record_var_scope_rs_self_parameter(
        &mut self,
        variable: &PsiNode<RsSelfParameter>,
        lifetime: Scope,
    ) {
        let variable = AnyRsElement::from(variable.clone());
        debug_assert!(variable != lifetime.element());
        self.var_map.insert(variable, lifetime);
    }

    pub fn record_rvalue_candidate(
        &mut self,
        expr: PsiNode<RsExpr>,
        candidate_type: RvalueCandidateType,
    ) {
        if let Some(lifetime) = &candidate_type.lifetime {
            debug_assert!(expr.node_key() != lifetime.element().node_key());
        }
        self.rvalue_candidates.insert(expr, candidate_type);
    }

    /// Returns the narrowest scope that encloses `scope`, if any.
    pub fn get_enclosing_scope(&self, scope: &Scope) -> Option<Scope> {
        self.parent_map.get(scope).map(|info| info.scope.clone())
    }

    /// Returns the lifetime of the local `variable`, if any.
    pub fn get_variable_scope_rs_pat_binding(
        &self,
        variable: &PsiNode<RsPatBinding>,
    ) -> Option<Scope> {
        self.var_map
            .get(&AnyRsElement::from(variable.clone()))
            .cloned()
    }

    /// Returns the lifetime of the local `variable`, if any.
    pub fn get_variable_scope_rs_self_parameter(
        &self,
        variable: &PsiNode<RsSelfParameter>,
    ) -> Option<Scope> {
        self.var_map
            .get(&AnyRsElement::from(variable.clone()))
            .cloned()
    }

    /// Finds the lowest common ancestor of two scopes.
    /// That is, finds the smallest scope which is greater than or equal to both `scope1` and
    /// `scope2`.
    pub fn get_lowest_common_ancestor(&self, scope1: &Scope, scope2: &Scope) -> Scope {
        if scope1 == scope2 {
            return scope1.clone();
        }

        // Get the depth of each scope's parent. If either scope has no parent, it must be the
        // root, which means we can stop immediately because the root must be the lowest common
        // ancestor.
        let Some(parent1) = self.parent_map.get(scope1) else {
            return scope1.clone();
        };
        let Some(parent2) = self.parent_map.get(scope2) else {
            return scope2.clone();
        };

        let mut current1 = scope1;
        let mut current2 = scope2;
        if parent1.depth > parent2.depth {
            // `parent1` is lower than `parent2`. Move `parent1` up until it's at the same depth as
            // `parent2`.
            current1 = &parent1.scope;
            for _ in 0..parent1.depth - parent2.depth - 1 {
                current1 = self.parent_of(current1);
            }
        } else if parent2.depth > parent1.depth {
            // `parent2` is lower than `parent1`.
            current2 = &parent2.scope;
            for _ in 0..parent2.depth - parent1.depth - 1 {
                current2 = self.parent_of(current2);
            }
        } else {
            // Both scopes are at the same depth, and we know they're not equal because that case
            // was tested for at the top of this function. So we can trivially move them both up
            // one level now.
            debug_assert!(parent1.depth != 0);
            current1 = &parent1.scope;
            current2 = &parent2.scope;
        }

        // Now both scopes are at the same level. We move upwards in lockstep until they match.
        while current1 != current2 {
            current1 = self.parent_of(current1);
            current2 = self.parent_of(current2);
        }

        current1.clone()
    }

    fn parent_of(&self, scope: &Scope) -> &Scope {
        &self
            .parent_map
            .get(scope)
            .expect("invariant: every non-root scope below a recorded depth has a parent")
            .scope
    }
}

/// Identifies the reason that a given expression is a rvalue candidate (see the
/// `rvalue_candidates` field for more information what rvalue candidates in general). In
/// constants, the `lifetime` field is `None` to indicate that certain expressions escape into
/// `'static` and should have no local cleanup scope.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RvalueCandidateType {
    pub target: PsiNode<RsExpr>,
    pub lifetime: Option<Scope>,
    pub kind: RvalueCandidateTypeKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RvalueCandidateTypeKind {
    Borrow,
    Pattern,
}

impl RvalueCandidateType {
    pub fn borrow(target: PsiNode<RsExpr>, lifetime: Option<Scope>) -> RvalueCandidateType {
        RvalueCandidateType {
            target,
            lifetime,
            kind: RvalueCandidateTypeKind::Borrow,
        }
    }

    pub fn pattern(target: PsiNode<RsExpr>, lifetime: Option<Scope>) -> RvalueCandidateType {
        RvalueCandidateType {
            target,
            lifetime,
            kind: RvalueCandidateTypeKind::Pattern,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
struct Context {
    /// The scope that contains any new variables declared, plus its depth in the scope tree.
    var_parent: Option<ScopeInfo>,

    /// Region parent of expressions, etc., plus its depth in the scope tree.
    parent: Option<ScopeInfo>,
}

struct RegionResolutionVisitor<'db> {
    db: &'db RoverDb,

    /// The generated scope tree.
    scope_tree: ScopeTree,

    ctx: Context,

    /// `terminating_scopes` is a set containing each statement, or conditional/repeating
    /// expression. These scopes are calling "terminating scopes" because, when attempting to find
    /// the scope of a temporary, by default we search up the enclosing scopes until we encounter
    /// the terminating scope. A conditional/repeating expression is one which is not guaranteed to
    /// execute exactly once upon entering the parent scope. This could be because the expression
    /// only executes conditionally, such as the expression `b` in `a && b`, or because the
    /// expression may execute many times, such as a loop body. The reason that we distinguish such
    /// expressions is that, upon exiting the parent scope, we cannot statically know how many
    /// times the expression executed, and thus if the expression creates temporaries we cannot
    /// know statically how many such temporaries we would have to cleanup. Therefore, we ensure
    /// that the temporaries never outlast the conditional/repeating expression, preventing the
    /// need for dynamic checks and/or arbitrary amounts of stack space. Terminating scopes end up
    /// being contained in a DestructionScope that contains the destructor's execution.
    terminating_scopes: FxHashSet<AnyRsElement>,
}

impl<'db> RegionResolutionVisitor<'db> {
    fn new(db: &'db RoverDb) -> RegionResolutionVisitor<'db> {
        RegionResolutionVisitor {
            db,
            scope_tree: ScopeTree::new(),
            ctx: Context::default(),
            terminating_scopes: FxHashSet::default(),
        }
    }

    fn visit_block(&mut self, block: &PsiNode<RsBlock>) {
        todo!()
    }

    fn visit_body(&mut self, body: Body) {
        todo!()
    }

    fn visit_match_arm(&mut self, arm: &PsiNode<RsMatchArm>) {
        todo!()
    }

    fn visit_pat(&mut self, pat: &PsiNode<RsPat>) {
        todo!()
    }

    fn visit_self_param(&mut self, self_: &PsiNode<RsSelfParameter>) {
        todo!()
    }

    fn visit_pat_binding(&mut self, binding: &PsiNode<RsPatBinding>) {
        if let Some(parent_scope) = self.ctx.var_parent.as_ref().map(|it| it.scope.clone()) {
            self.scope_tree
                .record_var_scope_rs_pat_binding(binding, parent_scope);
        }
    }

    fn visit_stmt(&mut self, stmt: &PsiNode<RsStmt>) {
        todo!()
    }

    fn visit_expr(&mut self, expr: &PsiNode<RsExpr>) {
        todo!()
    }

    fn visit_let_decl(&mut self, let_decl: &PsiNode<RsLetDecl>) {
        todo!()
    }

    fn walk_stmt(&mut self, stmt: &PsiNode<RsStmt>) {
        todo!()
    }

    fn walk_match_arm(&mut self, arm: &PsiNode<RsMatchArm>) {
        todo!()
    }

    fn walk_pat(&mut self, pat: &PsiNode<RsPat>) {
        todo!()
    }

    fn walk_expr(&mut self, expr: &PsiNode<RsExpr>) {
        todo!()
    }

    /// Records the current parent (if any) as the parent of `child_scope`. Returns the depth of
    /// `child_scope`.
    fn record_child_scope(&mut self, child_scope: Scope) -> ScopeDepth {
        let parent_info = self.ctx.parent.clone();
        // If `child_scope` has no parent, it must be the root node, and so has a depth of 1.
        // Otherwise, its depth is one more than its parent's.
        let depth = parent_info.as_ref().map_or(1, |it| it.depth + 1);
        self.scope_tree.record_scope_parent(child_scope, parent_info);
        depth
    }

    /// Records the current parent (if any) as the parent of `child_scope`, and sets `child_scope`
    /// as the new current parent.
    fn enter_scope(&mut self, child_scope: Scope) {
        let child_depth = self.record_child_scope(child_scope.clone());
        self.ctx.parent = Some(ScopeInfo::new(child_scope, child_depth));
    }

    fn enter_node_scope(&mut self, element: AnyRsElement) {
        // If node was previously marked as a terminating scope during the recursive visit of its
        // parent node in the AST, then we need to account for the destruction scope representing
        // the scope of the destructors that run immediately after it completes.
        if self.terminating_scopes.contains(&element) {
            self.enter_scope(Scope::Destruction(element.clone()));
        }
        self.enter_scope(Scope::Node(element));
    }

    fn resolve_local(&mut self, pat: Option<&PsiNode<RsPat>>, init: Option<&PsiNode<RsExpr>>) {
        todo!()
    }

    /// Returns `true` if `pat` match the `P&` non-terminal.
    ///
    /// ```text
    ///     P& = ref X
    ///        | StructName { ..., P&, ... }
    ///        | VariantName(..., P&, ...)
    ///        | [ ..., P&, ... ]
    ///        | ( ..., P&, ... )
    ///        | ... "|" P& "|" ...
    ///        | box P&
    /// ```
    fn is_binding_pat(&self, pat: &PsiNode<RsPat>) -> bool {
        todo!()
    }

    /// If `expr` matches the `E&` grammar, then records an extended rvalue scope as appropriate:
    ///
    /// ```text
    ///     E& = & ET
    ///        | StructName { ..., f: E&, ... }
    ///        | [ ..., E&, ... ]
    ///        | ( ..., E&, ... )
    ///        | {...; E&}
    ///        | box E&
    ///        | E& as ...
    ///        | ( E& )
    /// ```
    fn record_rvalue_scope_if_borrow_expr(
        &mut self,
        expr: &PsiNode<RsExpr>,
        lifetime: Option<&Scope>,
    ) {
        todo!()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Body {
    value: AnyRsElement,
    owner: AnyRsElement,
}

/// Per-body [`ScopeTree`]. The `context_owner` should be the owner of the body.
pub fn get_region_scope_tree(
    db: &RoverDb,
    context_owner: &AnyRsInferenceContextOwner,
) -> ScopeTree {
    let mut visitor = RegionResolutionVisitor::new(db);
    let Some(body) = context_owner.body(db) else {
        return visitor.scope_tree;
    };
    visitor.scope_tree.root_body = Some(body.clone());
    visitor.visit_body(Body {
        value: body,
        owner: context_owner.clone().into(),
    });
    visitor.scope_tree
}
