//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/ControlFlowGraph.kt

use std::sync::Arc;

use indexmap::IndexSet;
use rover_base::graph::{Direction, PresentableGraph, PresentableNodeData};
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsBlock, RsExpr, RsExprStmt, RsFunction, RsLetDecl, RsMacroExpr, RsPat, RsPatBinding, RsStmt,
};
use rover_syntax::red::SyntaxNode;
use rustc_hash::{FxBuildHasher, FxHashMap, FxHashSet};

use crate::dfa::cfg_builder::CFGBuilder;
use crate::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsNode};
use crate::psi::ext::{CfgUtilsExt, RsBlockExt, RsFunctionExt};
use crate::types::extensions::ExtensionsRsExprExt;
use crate::types::regions::ScopeTree;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(clippy::upper_case_acronyms)]
pub enum CFGNodeData {
    /// Any execution unit (e.g. expression, statement)
    AST(AnyRsElement),
    /// Execution start
    Entry,
    /// Normal execution end (e.g. after `main` function block)
    Exit,
    /// Any real (e.g. `panic!()` call) or imaginary (e.g. after infinite loop) execution end
    Termination,
    /// Supplementary node to build complex control flow (e.g. loops and pattern matching)
    Dummy,
    /// Start of any unreachable code (e.g. after `return`)
    Unreachable,
}

impl CFGNodeData {
    pub fn element(&self) -> Option<&AnyRsElement> {
        match self {
            CFGNodeData::AST(element) => Some(element),
            _ => None,
        }
    }
}

impl PresentableNodeData for CFGNodeData {
    fn text(&self) -> String {
        match self {
            CFGNodeData::AST(element) => match element.psi().as_ast() {
                Some(node) => syntax_cfg_text(node.syntax()).trim().to_owned(),
                None => format!("{:?}", element.kind()),
            },
            CFGNodeData::Entry => "Entry".to_owned(),
            CFGNodeData::Exit => "Exit".to_owned(),
            CFGNodeData::Termination => "Termination".to_owned(),
            CFGNodeData::Dummy => "Dummy".to_owned(),
            CFGNodeData::Unreachable => "Unreachable".to_owned(),
        }
    }
}

fn syntax_cfg_text(node: &SyntaxNode) -> String {
    match SyntaxKind::from_raw(node.kind()) {
        Some(SyntaxKind::BLOCK | SyntaxKind::BLOCK_EXPR) => "BLOCK".to_owned(),
        Some(SyntaxKind::IF_EXPR) => "IF".to_owned(),
        Some(SyntaxKind::WHILE_EXPR) => "WHILE".to_owned(),
        Some(SyntaxKind::LOOP_EXPR) => "LOOP".to_owned(),
        Some(SyntaxKind::FOR_EXPR) => "FOR".to_owned(),
        Some(SyntaxKind::MATCH_EXPR) => "MATCH".to_owned(),
        Some(SyntaxKind::LAMBDA_EXPR) => "CLOSURE".to_owned(),
        Some(SyntaxKind::EXPR_STMT) => {
            let stmt = RsExprStmt::cast(node.clone())
                .expect("invariant: the node has the kind of an expression statement");
            let attrs = stmt
                .outer_attr_list()
                .map(|attr| attr.syntax().text())
                .collect::<Vec<_>>()
                .join(", ");
            let expr = stmt
                .expr()
                .map(|expr| syntax_cfg_text(expr.syntax()))
                .unwrap_or_default();
            format!("{attrs} {expr};")
        }
        _ => node.text(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CFGEdgeData {
    pub exiting_scopes: Vec<AnyRsElement>,
}

impl CFGEdgeData {
    pub fn new(exiting_scopes: Vec<AnyRsElement>) -> CFGEdgeData {
        CFGEdgeData { exiting_scopes }
    }
}

/// A node of a [`CFGGraph`], addressed by its index.
pub type CFGNode = usize;

pub type CFGGraph = PresentableGraph<CFGNodeData, CFGEdgeData>;

/// The control-flow graph we use is built on the top of the PSI tree.
/// We do not operate with basic blocks, and therefore each tiny execution unit is represented in
/// the graph as a separate node.
///
/// For illustration, consider the following program:
/// ```text
/// fn main() {
///   let x = 42;
/// }
/// ```
/// The corresponding control-flow graph we build will consist of the following edges:
/// ```text
///   `Entry` -> `42`
///   `42` -> `x`
///   `x` -> `x`
///   `x` -> `let x = 42`
///   `let x = 42;` -> `BLOCK`
///   `BLOCK` -> `Exit`
///   `Exit` -> `Termination`
/// ```
///
/// You may see that the pattern bindings are duplicated here (`x` -> `x` edge).
/// This occurs because `x` nodes correspond to both `RsPatIdent` (parent) and `RsPatBinding`
/// (child).
pub struct ControlFlowGraph {
    pub owner: AnyRsElement,
    pub graph: CFGGraph,
    pub body: PsiNode<RsBlock>,
    pub region_scope_tree: Arc<ScopeTree>,
    pub entry: CFGNode,
    pub exit: CFGNode,
    pub unreachable_elements: IndexSet<AnyRsElement, FxBuildHasher>,
}

impl ControlFlowGraph {
    pub fn build_for(
        db: &RoverDb,
        body: &PsiNode<RsBlock>,
        region_scope_tree: Arc<ScopeTree>,
    ) -> ControlFlowGraph {
        let owner = body
            .parent(db)
            .and_then(AnyRsElement::from_psi_node)
            .expect("invariant: a function body has an owner element");
        let mut graph = CFGGraph::new();
        let entry = graph.add_node(CFGNodeData::Entry);
        let fn_exit = graph.add_node(CFGNodeData::Exit);
        let termination = graph.add_node(CFGNodeData::Termination);

        {
            let mut cfg_builder = CFGBuilder::new(
                db,
                &region_scope_tree,
                &mut graph,
                entry,
                fn_exit,
                termination,
            );
            let body_exit = cfg_builder.process(Some(body), entry);
            cfg_builder.add_contained_edge(body_exit, fn_exit);
            cfg_builder.add_contained_edge(fn_exit, termination);
        }

        let unreachable_elements = Self::collect_unreachable_elements(db, &graph, entry);

        ControlFlowGraph {
            owner,
            graph,
            body: body.clone(),
            region_scope_tree,
            entry,
            exit: fn_exit,
            unreachable_elements,
        }
    }

    /// Collects unreachable elements, i.e. elements cannot be reached by execution of the body.
    ///
    /// Only collects `RsExprStmt`s, `RsLetDecl`s and tail expressions, ignoring conditionally
    /// disabled.
    fn collect_unreachable_elements(
        db: &RoverDb,
        graph: &CFGGraph,
        entry: CFGNode,
    ) -> IndexSet<AnyRsElement, FxBuildHasher> {
        // In terms of our control-flow graph, an element's node is not reachable if it cannot be
        // fully executed, since `CFGBuilder` processes elements in post-order. But partially
        // executed elements should not be treated as unreachable because the execution actually
        // reaches them; only some parts of such elements should be treated as unreachable
        // instead.
        //
        // So, first of all, collect all the unexecuted elements (including partially executed).
        let mut unexecuted_elements: IndexSet<AnyRsElement, FxBuildHasher> = IndexSet::default();
        let fully_executed_nodes: FxHashSet<CFGNode> = graph
            .depth_first_traversal(entry, Direction::Outgoing, |_| true)
            .map(|node| node.index)
            .collect();
        graph.for_each_node(|node| {
            if !fully_executed_nodes.contains(&node.index)
                && let Some(element) = node.data.element()
            {
                unexecuted_elements.insert(element.clone());
            }
        });

        let unexecuted_stmts: Vec<PsiNode<RsStmt>> = unexecuted_elements
            .iter()
            .filter_map(|element| element.cast())
            .collect();
        let unexecuted_tail_exprs: Vec<PsiNode<RsExpr>> = unexecuted_elements
            .iter()
            .filter_map(|element| element.cast::<PsiNode<RsBlock>>())
            .filter_map(|block| {
                let expr = block.expanded_tail_expr(db)?;
                let executed_element = match expr.cast::<RsMacroExpr>() {
                    Some(macro_expr) => {
                        AnyRsElement::from_psi_node(macro_expr.macro_call(db)?.psi())
                    }
                    None => AnyRsElement::from_psi_node(expr.psi()),
                };
                executed_element
                    .is_some_and(|element| unexecuted_elements.contains(&element))
                    .then_some(expr)
            })
            .collect();

        let is_unexecuted = |element: PsiNode<RsNode>| {
            AnyRsElement::from_psi_node(element)
                .is_some_and(|element| unexecuted_elements.contains(&element))
        };

        // If `unexecuted` produces termination by itself (which means its inner expression type
        // is `TyNever`, see the corresponding checks below), it should be treated as unreachable
        // only if the execution does not reach the beginning of `unexecuted`. The latter means
        // that previous statement is not fully executed. This is needed in order not to treat
        // the first, basically reachable, `return` as unreachable.
        let is_unreachable = |unexecuted: PsiNode<RsNode>, inner_expr: Option<&PsiNode<RsExpr>>| {
            // Ignore conditionally disabled elements
            if !unexecuted.exists_after_expansion(db) {
                return false;
            }
            if inner_expr.is_some_and(|expr| !expr.exists_after_expansion(db)) {
                return false;
            }

            // Unexecuted element is definitely unreachable if its inner expression does not
            // produce termination
            if inner_expr.is_some_and(|expr| !expr.type_(db).is_never()) {
                return true;
            }

            // Otherwise, unexecuted element's child produces termination and therefore we
            // should check if it is really unreachable or just not fully executed
            let Some(parent_block) = unexecuted.ancestor_strict::<PsiNode<RsBlock>>(db) else {
                return false;
            };
            let block_stmts = parent_block.stmt_list(db);
            let Some(last_stmt) = block_stmts.last() else {
                return false;
            };
            let block_tail_expr = parent_block.expanded_tail_expr(db);
            let key = unexecuted.node_key();
            let index = block_stmts.iter().position(|stmt| stmt.node_key() == key);
            match index {
                Some(index) if index >= 1 => {
                    // `{ ... <unreachable>; <element>; ... }`
                    is_unexecuted(block_stmts[index - 1].psi())
                }
                _ if block_tail_expr.is_some_and(|expr| expr.node_key() == key) => {
                    // `{ ... <unreachable>; <element> }`
                    is_unexecuted(last_stmt.psi())
                }
                _ => false,
            }
        };

        let mut unreachable_elements: IndexSet<AnyRsElement, FxBuildHasher> = IndexSet::default();

        for stmt in &unexecuted_stmts {
            let inner_expr = if let Some(expr_stmt) = stmt.cast::<RsExprStmt>() {
                expr_stmt.expr(db)
            } else if let Some(let_decl) = stmt.cast::<RsLetDecl>() {
                let_decl.expr(db)
            } else {
                continue;
            };
            if is_unreachable(stmt.psi(), inner_expr.as_ref())
                && let Some(element) = AnyRsElement::from_psi_node(stmt.psi())
            {
                unreachable_elements.insert(element);
            }
        }
        for tail_expr in &unexecuted_tail_exprs {
            if is_unreachable(tail_expr.psi(), Some(tail_expr))
                && let Some(element) = AnyRsElement::from_psi_node(tail_expr.psi())
            {
                unreachable_elements.insert(element);
            }
        }

        unreachable_elements
    }

    pub fn build_local_index(&self, db: &RoverDb) -> FxHashMap<AnyRsElement, Vec<CFGNode>> {
        let mut table: FxHashMap<AnyRsElement, Vec<CFGNode>> = FxHashMap::default();

        if let Some(func) = self.body.parent(db).and_then(|it| it.cast::<RsFunction>()) {
            for param in func.value_parameters(db) {
                if let Some(pat) = param.syntax_node(db).pat() {
                    collect_formal_bindings(&pat, self.entry, &mut table);
                }
            }
        }

        self.graph.for_each_node(|node| {
            if let Some(element) = node.data.element() {
                table.entry(element.clone()).or_default().push(node.index);
            }
        });

        table
    }
}

/// Registers the bindings of the parameter pattern `pat` as defined at `entry`.
fn collect_formal_bindings(
    pat: &RsPat,
    entry: CFGNode,
    table: &mut FxHashMap<AnyRsElement, Vec<CFGNode>>,
) {
    for child in pat.syntax().children() {
        visit_formal(&child, entry, table);
    }
}

fn visit_formal(
    node: &SyntaxNode,
    entry: CFGNode,
    table: &mut FxHashMap<AnyRsElement, Vec<CFGNode>>,
) {
    let kind = node.kind();
    if RsPatBinding::can_cast(kind) {
        let binding = PsiNode::new(RsPatBinding::cast(node.clone()).expect("checked above"));
        if let Some(element) = AnyRsElement::from_psi_node(binding.psi()) {
            table.entry(element).or_default().push(entry);
        }
    } else if kind == SyntaxKind::PAT_FIELD.raw() || RsPat::can_cast(kind) {
        for child in node.children() {
            visit_formal(&child, entry, table);
        }
    }
}
