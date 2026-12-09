//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/ControlFlowGraph.kt

use std::sync::Arc;

use indexmap::IndexSet;
use rover_base::graph::{PresentableGraph, PresentableNodeData};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsBlock;
use rustc_hash::{FxBuildHasher, FxHashMap};

use crate::psi::element::{AnyRsElement, PsiNode};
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
        todo!()
    }
}

fn cfg_text(element: &AnyRsElement) -> String {
    todo!()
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
        todo!()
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
        todo!()
    }

    pub fn build_local_index(&self, db: &RoverDb) -> FxHashMap<AnyRsElement, Vec<CFGNode>> {
        todo!()
    }
}
