//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/regions/Scope.kt

use std::mem;

use indexmap::IndexMap;
use rover_base::text::TextRange;
use rover_db::RoverDb;
use rover_syntax::ast_traits::{AstChildren, AstNode};
use rover_syntax::generated::nodes::{
    RsBinaryExpr, RsBlock, RsElseBranch, RsExpr, RsLetDecl, RsMatchArm, RsPat, RsPatBinding,
    RsSelfParameter, RsStmt, RsValueParameterList,
};
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use crate::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode,
};
use crate::psi::ext::{
    RsBindingModeKind, RsBlockExt, RsExprExt, RsExprRsUnaryExprExt, RsInferenceContextOwnerExt,
    RsPatBindingExt, UnaryOperator,
};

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
        let db = self.db;
        let prev_ctx = self.ctx.clone();

        // We treat the tail expression in the block (if any) somewhat differently from the
        // statements. The issue has to do with temporary lifetimes. Consider the following:
        //
        //    quux({
        //        let inner = ... (&bar()) ...;
        //
        //        (... (&foo()) ...) // (the tail expression)
        //    }, other_argument());
        //
        // Each of the statements within the block is a terminating scope, and thus a temporary
        // (e.g., the result of calling `bar()` in the initializer expression for
        // `let inner = ...;`) will be cleaned up immediately after its corresponding statement
        // (i.e., `let inner = ...;`) executes.
        //
        // On the other hand, temporaries associated with evaluating the tail expression for the
        // block are assigned lifetimes so that they will be cleaned up as part of the terminating
        // scope *surrounding* the block expression. Here, the terminating scope for the block
        // expression is the `quux(..)` call; so those temporaries will only be cleaned up *after*
        // both `other_argument()` has run and also the call to `quux(..)` itself has returned.

        self.enter_node_scope(element_of(block));
        self.ctx.var_parent = self.ctx.parent.clone();

        let stmts_and_tail = block.expanded_stmts_and_tail_expr(db);
        let (stmts, tail_expr) = &*stmts_and_tail;
        for stmt in stmts {
            let Some(let_decl) = stmt.cast::<RsLetDecl>() else {
                self.visit_stmt(stmt);
                continue;
            };
            let let_else_branch = let_decl
                .try_syntax_node(db)
                .and_then(|it| it.let_else_branch());
            match let_else_branch {
                Some(let_else_branch) => {
                    // Let-else has a special lexical structure for variables.
                    // First we take a checkpoint of the current scope context here.
                    let checkpoint = self.ctx.clone();

                    self.enter_scope(Scope::Remainder {
                        element: block.clone(),
                        let_decl,
                    });
                    self.ctx.var_parent = self.ctx.parent.clone();
                    self.visit_stmt(stmt);

                    // We need to back out temporarily to the last enclosing scope for the `else`
                    // block, so that even the temporaries receiving extended lifetime will be
                    // dropped inside this block.
                    let after_stmt = mem::replace(&mut self.ctx, checkpoint);

                    if let Some(else_block) = let_else_branch.block().map(PsiNode::new) {
                        self.terminating_scopes.insert(element_of(&else_block));
                        self.visit_block(&else_block);
                    }

                    // From now on, we continue normally.
                    self.ctx = after_stmt;
                }
                None => {
                    // Each declaration introduces a subscope for bindings introduced by the
                    // declaration; this subscope covers a suffix of the block. Each subscope in a
                    // block has the previous subscope in the block as a parent, except for the
                    // first such subscope, which has the block itself as a parent.
                    self.enter_scope(Scope::Remainder {
                        element: block.clone(),
                        let_decl,
                    });
                    self.ctx.var_parent = self.ctx.parent.clone();
                    self.visit_stmt(stmt);
                }
            }
        }
        if let Some(tail_expr) = tail_expr {
            self.visit_expr(tail_expr);
        }

        self.ctx = prev_ctx;
    }

    fn visit_body(&mut self, body: Body) {
        let Body { value: body, owner } = body;

        // Save all state that is specific to the outer function body.
        // These will be restored once down below, once we've visited the body.
        let outer_ctx = self.ctx.clone();
        let outer_terminating_scopes = mem::take(&mut self.terminating_scopes);

        self.terminating_scopes.insert(body.clone());

        self.enter_scope(Scope::CallSite(body.clone()));
        self.enter_scope(Scope::Arguments(body.clone()));

        // The arguments and `self` are parented to the fn.
        self.ctx.var_parent = self.ctx.parent.take();
        if let Some(parameters) = self.value_parameter_list(&owner) {
            if let Some(self_parameter) = parameters.self_parameter() {
                self.visit_self_param(&PsiNode::new(self_parameter));
            }
            for parameter in parameters.value_parameter_list() {
                if let Some(pat) = parameter.pat() {
                    self.visit_pat(&PsiNode::new(pat));
                }
            }
        }

        // The body of the every fn is a root scope.
        self.ctx.parent = self.ctx.var_parent.clone();
        match owner {
            AnyRsElement::Function(_) => {
                if let Some(block) = body.cast::<PsiNode<RsBlock>>() {
                    self.visit_block(&block);
                }
            }
            AnyRsElement::LambdaExpr(_) => {
                if let Some(expr) = body.cast::<PsiNode<RsExpr>>() {
                    self.visit_expr(&expr);
                }
            }
            _ => {
                // Only functions have an outer terminating (drop) scope, while temporaries in
                // constant initializers may be 'static, but only according to rvalue lifetime
                // semantics, using the same syntactical rules used for let initializers.
                //
                // e.g., in `let x = &f();`, the temporary holding the result from the `f()` call
                // lives for the entirety of the surrounding block.
                //
                // Similarly, `const X: ... = &f();` would have the result of `f()` live for
                // `'static`, implying (if Drop restrictions on constants ever get lifted) that
                // the value *could* have a destructor, but it'd get leaked instead of the
                // destructor running during the evaluation of `X` (if at all allowed by CTFE).
                //
                // However, `const Y: ... = g(&f());`, like `let y = g(&f());`, would *not* let
                // the `f()` temporary escape into an outer scope (i.e., `'static`), which means
                // that after `g` returns, it drops, and all the associated destruction scope
                // rules apply.
                self.ctx.var_parent = None;
                if let Some(expr) = body.cast::<PsiNode<RsExpr>>() {
                    self.resolve_local(None, Some(&expr));
                }
            }
        }

        // Restore context we had at the start.
        self.ctx = outer_ctx;
        self.terminating_scopes = outer_terminating_scopes;
    }

    /// The parameters of `owner` if it is a function or a closure.
    fn value_parameter_list(&self, owner: &AnyRsElement) -> Option<RsValueParameterList> {
        match owner {
            AnyRsElement::Function(function) => {
                function.try_syntax_node(self.db)?.value_parameter_list()
            }
            AnyRsElement::LambdaExpr(lambda) => {
                lambda.try_syntax_node(self.db)?.value_parameter_list()
            }
            _ => None,
        }
    }

    fn visit_match_arm(&mut self, arm: &PsiNode<RsMatchArm>) {
        let Some(ast) = arm.try_syntax_node(self.db) else {
            return;
        };
        let prev_ctx = self.ctx.clone();

        self.enter_scope(Scope::Node(element_of(arm)));
        self.ctx.var_parent = self.ctx.parent.clone();

        if let Some(expr) = ast.expr() {
            self.terminating_scopes.insert(ast_element(expr));
        }

        if let Some(guard_expr) = ast.match_arm_guard().and_then(|guard| guard.expr()) {
            self.terminating_scopes.insert(ast_element(guard_expr));
        }

        self.walk_match_arm(arm);

        self.ctx = prev_ctx;
    }

    fn visit_pat(&mut self, pat: &PsiNode<RsPat>) {
        self.record_child_scope(Scope::Node(element_of(pat)));
        self.walk_pat(pat);
    }

    fn visit_self_param(&mut self, self_: &PsiNode<RsSelfParameter>) {
        self.record_child_scope(Scope::Node(element_of(self_)));
        if let Some(parent_scope) = self.ctx.var_parent.as_ref().map(|it| it.scope.clone()) {
            self.scope_tree
                .record_var_scope_rs_self_parameter(self_, parent_scope);
        }
    }

    fn visit_pat_binding(&mut self, binding: &PsiNode<RsPatBinding>) {
        if let Some(parent_scope) = self.ctx.var_parent.as_ref().map(|it| it.scope.clone()) {
            self.scope_tree
                .record_var_scope_rs_pat_binding(binding, parent_scope);
        }
    }

    fn visit_stmt(&mut self, stmt: &PsiNode<RsStmt>) {
        // Every statement will clean up the temporaries created during execution of that
        // statement. Therefore each statement has an associated destruction scope that represents
        // the scope of the statement plus its destructors, and thus the scope for which regions
        // referenced by the destructors need to survive.
        let stmt_element = element_of(stmt);
        self.terminating_scopes.insert(stmt_element.clone());

        let prev_parent = self.ctx.parent.clone();
        self.enter_node_scope(stmt_element);

        self.walk_stmt(stmt);

        self.ctx.parent = prev_parent;
    }

    fn visit_expr(&mut self, expr: &PsiNode<RsExpr>) {
        let db = self.db;
        let Some(ast) = expr.try_syntax_node(db) else {
            return;
        };
        let prev_ctx = self.ctx.clone();
        self.enter_node_scope(element_of(expr));

        match &ast {
            // Conditional or repeating scopes are always terminating scopes, meaning that
            // temporaries cannot outlive them. This ensures fixed size stacks.
            RsExpr::BinaryExpr(binary) if is_short_circuiting(binary) => {
                // expr is a short circuiting operator (|| or &&). As its functionality can't be
                // overridden by traits, it always processes bool sub-expressions. bools are Copy
                // and thus we can drop any temporaries in evaluation (read) order (with the
                // exception of potentially failing let expressions). We achieve this by
                // enclosing the operands in a terminating scope, both the LHS and the RHS.

                // We optimize this a little in the presence of chains. Chains like a && b && c
                // get lowered to AND(AND(a, b), c). In here, b and c are RHS, while a is the only
                // LHS operand in that chain. This holds true for longer chains as well: the
                // leading operand is always the only LHS operand that is not a binop itself.
                // Putting a binop like AND(a, b) into a terminating scope is not useful, thus we
                // only put the LHS into a terminating scope if it is not a binop.
                if let Some(lhs) = binary.left() {
                    let terminate_lhs = match &lhs {
                        // let expressions can create temporaries that live on
                        RsExpr::LetExpr(_) => false,
                        // binops already drop their temporaries, so there is no need to put them
                        // into a terminating scope. This is purely an optimization to reduce the
                        // number of terminating scopes.
                        RsExpr::BinaryExpr(lhs) if is_short_circuiting(lhs) => false,
                        // otherwise: mark it as terminating
                        _ => true,
                    };
                    if terminate_lhs {
                        self.terminating_scopes.insert(ast_element(lhs));
                    }
                }

                // `Let` expressions (in a let-chain) shouldn't be terminating, as their
                // temporaries should live beyond the immediate expression
                if let Some(rhs) = binary.right() {
                    if !matches!(rhs, RsExpr::LetExpr(_)) {
                        self.terminating_scopes.insert(ast_element(rhs));
                    }
                }
            }

            RsExpr::IfExpr(if_expr) => {
                if let Some(block) = if_expr.block() {
                    self.terminating_scopes.insert(ast_element(block));
                }
                if let Some(else_block) = if_expr.else_branch().and_then(|it| it.block()) {
                    self.terminating_scopes.insert(ast_element(else_block));
                }
            }

            RsExpr::LoopExpr(_) | RsExpr::WhileExpr(_) | RsExpr::ForExpr(_) => {
                if let Some(block) = looplike_block(&ast) {
                    self.terminating_scopes.insert(ast_element(block));
                }
            }

            _ => {}
        }

        match ast {
            // Manually recurse over closures and inline consts, because they are the only case of
            // nested bodies that share the parent environment.
            RsExpr::LambdaExpr(lambda) => {
                if let Some(body) = lambda.expr() {
                    self.visit_body(Body {
                        value: ast_element(body),
                        owner: element_of(expr),
                    });
                }
            }

            RsExpr::BinaryExpr(binary) if expr.is_assign_binary_expr(db) => {
                self.visit_opt_expr(binary.right());
                self.visit_opt_expr(binary.left());
            }

            RsExpr::IfExpr(if_expr) => {
                let expr_ctx = self.ctx.clone();
                let block = if_expr.block().map(PsiNode::new);
                if let Some(block) = &block {
                    self.enter_scope(Scope::IfThen(block.clone()));
                }
                self.ctx.var_parent = self.ctx.parent.clone();
                self.visit_opt_expr(if_expr.condition().and_then(|it| it.expr()));
                if let Some(block) = &block {
                    self.visit_block(block);
                }
                self.ctx = expr_ctx;
                self.visit_else_branch(if_expr.else_branch());
            }

            _ => self.walk_expr(expr),
        }

        self.ctx = prev_ctx;
    }

    fn visit_let_decl(&mut self, let_decl: &PsiNode<RsLetDecl>) {
        let Some(ast) = let_decl.try_syntax_node(self.db) else {
            return;
        };
        let pat = ast.pat().map(PsiNode::new);
        let init = ast.expr().map(PsiNode::new);
        self.resolve_local(pat.as_ref(), init.as_ref());
    }

    fn visit_else_branch(&mut self, else_branch: Option<RsElseBranch>) {
        let Some(else_branch) = else_branch else {
            return;
        };
        self.visit_opt_block(else_branch.block());
        self.visit_opt_expr(else_branch.if_expr().map(RsExpr::IfExpr));
    }

    fn visit_opt_block(&mut self, block: Option<RsBlock>) {
        if let Some(block) = block {
            self.visit_block(&PsiNode::new(block));
        }
    }

    fn visit_opt_expr(&mut self, expr: Option<RsExpr>) {
        if let Some(expr) = expr {
            self.visit_expr(&PsiNode::new(expr));
        }
    }

    fn visit_exprs(&mut self, exprs: impl IntoIterator<Item = RsExpr>) {
        for expr in exprs {
            self.visit_expr(&PsiNode::new(expr));
        }
    }

    fn visit_opt_pat(&mut self, pat: Option<RsPat>) {
        if let Some(pat) = pat {
            self.visit_pat(&PsiNode::new(pat));
        }
    }

    fn visit_pats(&mut self, pats: impl IntoIterator<Item = RsPat>) {
        for pat in pats {
            self.visit_pat(&PsiNode::new(pat));
        }
    }

    fn walk_stmt(&mut self, stmt: &PsiNode<RsStmt>) {
        match stmt.try_syntax_node(self.db) {
            Some(RsStmt::LetDecl(let_decl)) => self.visit_let_decl(&PsiNode::new(let_decl)),
            Some(RsStmt::ExprStmt(expr_stmt)) => self.visit_opt_expr(expr_stmt.expr()),
            _ => {}
        }
    }

    fn walk_match_arm(&mut self, arm: &PsiNode<RsMatchArm>) {
        let Some(ast) = arm.try_syntax_node(self.db) else {
            return;
        };
        self.visit_opt_pat(ast.pat());
        self.visit_opt_expr(ast.match_arm_guard().and_then(|guard| guard.expr()));
        self.visit_opt_expr(ast.expr());
    }

    fn walk_pat(&mut self, pat: &PsiNode<RsPat>) {
        let Some(ast) = pat.try_syntax_node(self.db) else {
            return;
        };
        match ast {
            RsPat::PatTupleStruct(it) => self.visit_pats(it.pat_list()),
            RsPat::PatIdent(it) => {
                if let Some(binding) = it.pat_binding() {
                    self.visit_pat_binding(&PsiNode::new(binding));
                }
                self.visit_opt_pat(it.pat());
            }
            RsPat::PatStruct(it) => {
                for field in it.pat_field_list() {
                    if let Some(binding) = field.pat_binding() {
                        self.visit_pat_binding(&PsiNode::new(binding));
                    }
                    self.visit_opt_pat(field.pat_field_full().and_then(|full| full.pat()));
                }
            }
            RsPat::OrPat(it) => self.visit_pats(it.pat_list()),
            RsPat::PatTup(it) => self.visit_pats(it.pat_list()),
            RsPat::PatBox(it) => self.visit_opt_pat(it.pat()),
            RsPat::PatRef(it) => self.visit_opt_pat(it.pat()),
            RsPat::PatConst(it) => self.visit_opt_expr(it.expr()),
            RsPat::PatRange(it) => {
                for pat_const in it.pat_const_list() {
                    self.visit_opt_expr(pat_const.expr());
                }
            }
            RsPat::PatSlice(it) => self.visit_pats(it.pat_list()),
            _ => {}
        }
    }

    fn walk_expr(&mut self, expr: &PsiNode<RsExpr>) {
        let db = self.db;
        let Some(ast) = expr.try_syntax_node(db) else {
            return;
        };
        match ast {
            RsExpr::ArrayExpr(it) => self.visit_exprs(it.expr_list()),
            RsExpr::StructLiteral(it) => {
                if let Some(body) = it.struct_literal_body() {
                    self.visit_exprs(
                        body.struct_literal_field_list()
                            .filter_map(|field| field.expr()),
                    );
                    self.visit_opt_expr(body.expr());
                }
            }
            RsExpr::TupleExpr(it) => self.visit_exprs(it.expr_list()),
            RsExpr::CallExpr(it) => {
                self.visit_opt_expr(it.expr());
                if let Some(arguments) = it.value_argument_list() {
                    self.visit_exprs(arguments.expr_list());
                }
            }
            RsExpr::DotExpr(it) => {
                self.visit_opt_expr(it.expr());
                if let Some(arguments) = it
                    .method_call()
                    .and_then(|method_call| method_call.value_argument_list())
                {
                    self.visit_exprs(arguments.expr_list());
                }
            }
            RsExpr::BinaryExpr(it) => {
                if expr.is_assign_binary_expr(db) {
                    self.visit_opt_expr(it.right());
                    self.visit_opt_expr(it.left());
                } else {
                    self.visit_opt_expr(it.left());
                    self.visit_opt_expr(it.right());
                }
            }
            RsExpr::UnaryExpr(it) => self.visit_opt_expr(it.expr()),
            RsExpr::CastExpr(it) => self.visit_opt_expr(it.expr()),
            RsExpr::TryExpr(it) => self.visit_opt_expr(it.expr()),
            RsExpr::ParenExpr(it) => self.visit_opt_expr(it.expr()),
            RsExpr::RangeExpr(it) => self.visit_exprs(it.expr_list()),
            RsExpr::LetExpr(it) => {
                self.visit_opt_expr(it.expr());
                self.visit_opt_pat(it.pat());
            }
            RsExpr::IfExpr(it) => {
                self.visit_opt_expr(it.condition().and_then(|condition| condition.expr()));
                self.visit_opt_block(it.block());
                self.visit_else_branch(it.else_branch());
            }
            RsExpr::LoopExpr(it) => self.visit_opt_block(it.block()),
            RsExpr::WhileExpr(it) => {
                self.visit_opt_expr(it.condition().and_then(|condition| condition.expr()));
                self.visit_opt_block(it.block());
            }
            RsExpr::ForExpr(it) => {
                self.visit_opt_expr(it.expr());
                self.visit_opt_pat(it.pat());
                self.visit_opt_block(it.block());
            }
            RsExpr::MatchExpr(it) => {
                self.visit_opt_expr(it.expr());
                if let Some(match_body) = it.match_body() {
                    for arm in match_body.match_arm_list() {
                        self.visit_match_arm(&PsiNode::new(arm));
                    }
                }
            }
            RsExpr::BlockExpr(it) => self.visit_opt_block(it.block()),
            RsExpr::IndexExpr(it) => self.visit_exprs(it.expr_list()),
            RsExpr::BreakExpr(it) => self.visit_opt_expr(it.expr()),
            RsExpr::RetExpr(it) => self.visit_opt_expr(it.expr()),
            RsExpr::YieldExpr(it) => self.visit_opt_expr(it.expr()),
            _ => {}
        }
    }

    /// Records the current parent (if any) as the parent of `child_scope`. Returns the depth of
    /// `child_scope`.
    fn record_child_scope(&mut self, child_scope: Scope) -> ScopeDepth {
        let parent_info = self.ctx.parent.clone();
        // If `child_scope` has no parent, it must be the root node, and so has a depth of 1.
        // Otherwise, its depth is one more than its parent's.
        let depth = parent_info.as_ref().map_or(1, |it| it.depth + 1);
        self.scope_tree
            .record_scope_parent(child_scope, parent_info);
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
        let block_scope = self.ctx.var_parent.as_ref().map(|it| it.scope.clone());

        // As an exception to the normal rules governing temporary lifetimes, initializers in a
        // let have a temporary lifetime of the enclosing block. This means that e.g., a program
        // like the following is legal:
        //
        //     let ref x = HashMap::new();
        //
        // Because the hash map will be freed in the enclosing block.
        //
        // We express the rules more formally based on 3 grammars (defined fully in the helpers
        // below that implement them):
        //
        // 1. `E&`, which matches expressions like `&<rvalue>` that own a pointer into the stack.
        //
        // 2. `P&`, which matches patterns like `ref x` or `(ref x, ref y)` that produce ref
        //    bindings into the value they are matched against or something (at least partially)
        //    owned by the value they are matched against. (By partially owned, I mean that
        //    creating a binding into a ref-counted or managed value would still count.)
        //
        // 3. `ET`, which matches both rvalues like `foo()` as well as places based on rvalues
        //    like `foo().x[2].y`.
        //
        // A subexpression `<rvalue>` that appears in a let initializer `let pat [: ty] = expr`
        // has an extended temporary lifetime if any of the following conditions are met:
        //
        // A. `pat` matches `P&` and `expr` matches `ET`
        //    (covers cases where `pat` creates ref bindings into an rvalue produced by `expr`)
        // B. `ty` is a borrowed pointer and `expr` matches `ET`
        //    (covers cases where coercion creates a borrow)
        // C. `expr` matches `E&`
        //    (covers cases `expr` borrows an rvalue that is then assigned to memory owned by the
        //    binding)
        //
        // Here are some examples hopefully giving an intuition where each rule comes into play
        // and why:
        //
        // Rule A. `let (ref x, ref y) = (foo().x, 44)`. The rvalue `(22, 44)` would have an
        // extended lifetime, but not `foo()`.
        //
        // Rule B. `let x = &foo().x`. The rvalue `foo()` would have extended lifetime.
        //
        // In some cases, multiple rules may apply (though not to the same rvalue). For example:
        //
        //     let ref x = [&a(), &b()];
        //
        // Here, the expression `[...]` has an extended lifetime due to rule A, but the inner
        // rvalues `a()` and `b()` have an extended lifetime due to rule C.

        if let Some(init) = init {
            self.record_rvalue_scope_if_borrow_expr(init, block_scope.as_ref());

            if pat.is_some_and(|pat| self.is_binding_pat(pat)) {
                self.scope_tree.record_rvalue_candidate(
                    init.clone(),
                    RvalueCandidateType::pattern(init.clone(), block_scope),
                );
            }

            self.visit_expr(init);
        }
        if let Some(pat) = pat {
            self.visit_pat(pat);
        }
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
        // Note that the code below looks for *explicit* refs only, that is, it won't know about
        // *implicit* refs.
        //
        // This is not a problem. For example, consider
        //
        //      let (ref x, ref y) = (Foo { .. }, Bar { .. });
        //
        // Due to the explicit refs on the left hand side, the below code would signal that the
        // temporary value on the right hand side should live until the end of the enclosing block
        // (as opposed to being dropped after the let is complete).
        //
        // To create an implicit ref, however, you must have a borrowed value on the RHS already,
        // as in this example:
        //
        //      let Foo { x, .. } = &Foo { x: ..., ... };
        //
        // in place of
        //
        //      let Foo { ref x, .. } = Foo { ... };
        //
        // In the former case (the implicit ref version), the temporary is created by the &
        // expression, and its lifetime would be extended to the end of the block (due to a
        // different rule, not the below code).
        let Some(ast) = pat.try_syntax_node(self.db) else {
            return false;
        };
        let any_binding_pat =
            |mut pats: AstChildren<RsPat>| pats.any(|it| self.is_binding_pat(&PsiNode::new(it)));
        match ast {
            RsPat::PatIdent(it) => it.pat_binding().is_some_and(|binding| {
                matches!(
                    PsiNode::new(binding).binding_kind(self.db),
                    RsBindingModeKind::BindByReference(_)
                )
            }),
            RsPat::PatStruct(it) => it.pat_field_list().any(|field| {
                field
                    .pat_field_full()
                    .and_then(|full| full.pat())
                    .is_some_and(|field_pat| self.is_binding_pat(&PsiNode::new(field_pat)))
            }),
            RsPat::PatSlice(it) => any_binding_pat(it.pat_list()),
            RsPat::OrPat(it) => any_binding_pat(it.pat_list()),
            RsPat::PatTupleStruct(it) => any_binding_pat(it.pat_list()),
            RsPat::PatTup(it) => any_binding_pat(it.pat_list()),
            RsPat::PatBox(it) => it
                .pat()
                .is_some_and(|sub_pat| self.is_binding_pat(&PsiNode::new(sub_pat))),
            _ => false,
        }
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
        let db = self.db;
        let Some(ast) = expr.try_syntax_node(db) else {
            return;
        };
        match ast {
            RsExpr::UnaryExpr(unary) => {
                let op = PsiNode::new(unary.clone()).operator_type(db);
                if let Some(subexpr) = unary.expr().map(PsiNode::new) {
                    if matches!(op, UnaryOperator::Ref | UnaryOperator::RefMut) {
                        self.record_rvalue_scope_if_borrow_expr(&subexpr, lifetime);
                        self.scope_tree.record_rvalue_candidate(
                            subexpr.clone(),
                            RvalueCandidateType::borrow(subexpr, lifetime.cloned()),
                        );
                    }
                }
            }
            RsExpr::StructLiteral(literal) => {
                let fields = literal
                    .struct_literal_body()
                    .into_iter()
                    .flat_map(|body| body.struct_literal_field_list());
                for field_expr in fields.filter_map(|field| field.expr()) {
                    self.record_rvalue_scope_if_borrow_expr(&PsiNode::new(field_expr), lifetime);
                }
            }
            RsExpr::ArrayExpr(array) => {
                for subexpr in array.expr_list() {
                    self.record_rvalue_scope_if_borrow_expr(&PsiNode::new(subexpr), lifetime);
                }
            }
            RsExpr::TupleExpr(tuple) => {
                for subexpr in tuple.expr_list() {
                    self.record_rvalue_scope_if_borrow_expr(&PsiNode::new(subexpr), lifetime);
                }
            }
            RsExpr::CastExpr(cast) => {
                if let Some(subexpr) = cast.expr() {
                    self.record_rvalue_scope_if_borrow_expr(&PsiNode::new(subexpr), lifetime);
                }
            }
            RsExpr::BlockExpr(block_expr) => {
                let tail_expr = block_expr
                    .block()
                    .and_then(|block| PsiNode::new(block).expanded_tail_expr(db));
                if let Some(subexpr) = tail_expr {
                    self.record_rvalue_scope_if_borrow_expr(&subexpr, lifetime);
                }
            }
            _ => {}
        }
    }
}

fn element_of<N: AstNode>(node: &PsiNode<N>) -> AnyRsElement {
    AnyRsElement::from_psi_node(node.upcast())
        .expect("invariant: every Rust PSI element is an AnyRsElement")
}

fn ast_element<N: AstNode>(node: N) -> AnyRsElement {
    element_of(&PsiNode::new(node))
}

/// Whether `binary` is `a && b` or `a || b`.
fn is_short_circuiting(binary: &RsBinaryExpr) -> bool {
    binary
        .binary_op()
        .is_some_and(|op| op.andand().is_some() || op.oror().is_some())
}

/// The body of a `loop`, `while` or `for` expression.
fn looplike_block(expr: &RsExpr) -> Option<RsBlock> {
    match expr {
        RsExpr::LoopExpr(it) => it.block(),
        RsExpr::WhileExpr(it) => it.block(),
        RsExpr::ForExpr(it) => it.block(),
        _ => None,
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
