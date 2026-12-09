//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/decl/MacroGraph.kt

use rover_base::graph::{Node, PresentableGraph, PresentableNodeData};
use rover_db::RoverDb;
use rover_syntax::red::SyntaxElement;

use super::fragment_kind::FragmentKind;
use super::matcher::Matcher;
use crate::psi::ext::AnyRsMacroDefinitionBase;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum MGNodeData {
    Literal(SyntaxElement),
    Fragment(FragmentKind),
    Start,
    End,
    BranchStart,
    BranchEnd,
}

impl PresentableNodeData for MGNodeData {
    fn text(&self) -> String {
        match self {
            MGNodeData::Literal(value) => value.text(),
            MGNodeData::Fragment(kind) => kind.to_string(),
            MGNodeData::Start => "START".to_owned(),
            MGNodeData::End => "END".to_owned(),
            MGNodeData::BranchStart => "[S]".to_owned(),
            MGNodeData::BranchEnd => "[E]".to_owned(),
        }
    }
}

/// A graph of all the token sequences a `macro_rules!` definition accepts. Node `0` is
/// [`MGNodeData::Start`].
pub type MacroGraph = PresentableGraph<MGNodeData, ()>;
pub type MacroGraphNode = Node<MGNodeData>;

/// Builds the [`MacroGraph`] of a macro definition. Nodes are addressed by their index in the
/// graph.
#[derive(Debug)]
pub struct MacroGraphBuilder {
    macro_: AnyRsMacroDefinitionBase,
    graph: MacroGraph,
    preds: Vec<usize>,
    result: Option<usize>,
}

impl MacroGraphBuilder {
    pub fn new(macro_: AnyRsMacroDefinitionBase) -> MacroGraphBuilder {
        MacroGraphBuilder {
            macro_,
            graph: MacroGraph::new(),
            preds: Vec::new(),
            result: None,
        }
    }

    pub fn build(self, db: &RoverDb) -> Option<MacroGraph> {
        todo!()
    }

    fn pred(&self) -> usize {
        *self
            .preds
            .last()
            .expect("invariant: `pred` is only used while processing a matcher")
    }

    fn process(&mut self, matcher: &Matcher, pred: usize) -> usize {
        todo!()
    }

    fn add_node(&mut self, node_data: MGNodeData, preds: &[usize]) -> usize {
        let new_node = self.graph.add_node(node_data);
        for &pred in preds {
            self.add_edge(pred, new_node);
        }
        new_node
    }

    fn add_edge(&mut self, source: usize, target: usize) {
        self.graph.add_edge(source, target, ());
    }

    fn finish_with(&mut self, value: usize) {
        self.result = Some(value);
    }

    fn process_matcher(&mut self, matcher: &Matcher) {
        todo!()
    }
}
