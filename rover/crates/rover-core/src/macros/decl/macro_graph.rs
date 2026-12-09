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

    pub fn build(mut self, db: &RoverDb) -> Option<MacroGraph> {
        let matcher = Matcher::build_for(db, &self.macro_)?;
        let start = self.add_node(MGNodeData::Start, &[]);
        let exit = self.process(&matcher, start);
        self.add_node(MGNodeData::End, &[exit]);
        Some(self.graph)
    }

    fn pred(&self) -> usize {
        *self
            .preds
            .last()
            .expect("invariant: `pred` is only used while processing a matcher")
    }

    fn process(&mut self, matcher: &Matcher, pred: usize) -> usize {
        self.result = None;
        let old_preds_len = self.preds.len();
        self.preds.push(pred);
        self.process_matcher(matcher);
        self.preds.pop();
        debug_assert_eq!(self.preds.len(), old_preds_len);

        self.result
            .expect("invariant: processing ended inconclusively")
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
        match matcher {
            Matcher::Fragment(kind) => {
                let node = self.add_node(MGNodeData::Fragment(*kind), &[self.pred()]);
                self.finish_with(node);
            }
            Matcher::Literal(value) => {
                let node = self.add_node(MGNodeData::Literal(value.clone()), &[self.pred()]);
                self.finish_with(node);
            }
            Matcher::Sequence(matchers) => {
                let exit = matchers.iter().fold(self.pred(), |acc, sub_matcher| {
                    self.process(sub_matcher, acc)
                });
                self.finish_with(exit);
            }
            Matcher::Choice(matchers) => {
                let branch_start = self.add_node(MGNodeData::BranchStart, &[self.pred()]);
                let variants_exits: Vec<usize> = matchers
                    .iter()
                    .map(|variant| self.process(variant, branch_start))
                    .collect();
                let branch_end = self.add_node(MGNodeData::BranchEnd, &variants_exits);
                self.finish_with(branch_end);
            }
            Matcher::Optional(matcher) => {
                let branch_start = self.add_node(MGNodeData::BranchStart, &[self.pred()]);
                let opt_matcher_exit = self.process(matcher, branch_start);
                let branch_end = self.add_node(MGNodeData::BranchEnd, &[opt_matcher_exit]);
                self.add_edge(branch_start, branch_end);
                self.finish_with(branch_end);
            }
            Matcher::Repeat {
                matchers,
                separator,
            } => {
                let branch_end = self.add_node(MGNodeData::BranchEnd, &[self.pred()]);
                let sub_matchers_exit = matchers.iter().fold(branch_end, |acc, sub_matcher| {
                    self.process(sub_matcher, acc)
                });
                let branch_start = self.add_node(MGNodeData::BranchStart, &[sub_matchers_exit]);
                match separator {
                    Some(separator) => {
                        let separator_node =
                            self.add_node(MGNodeData::Literal(separator.clone()), &[branch_start]);
                        self.add_edge(separator_node, branch_end);
                    }
                    None => self.add_edge(branch_start, branch_end),
                }
                self.finish_with(branch_start);
            }
        }
    }
}
