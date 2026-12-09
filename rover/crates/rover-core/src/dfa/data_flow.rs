//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/DataFlow.kt

use std::ops::Range;
use std::sync::Arc;

use rover_base::graph::Direction;
use rover_db::RoverDb;
use rustc_hash::FxHashMap;

use crate::dfa::control_flow_graph::{CFGNode, ControlFlowGraph};
use crate::psi::element::AnyRsElement;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EntryOrExit {
    Entry,
    Exit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FlowDirection {
    Forward,
    Backward,
}

pub struct DataFlowContext<O: DataFlowOperator> {
    cfg: Arc<ControlFlowGraph>,
    oper: O,
    bits_per_element: usize,
    flow_direction: FlowDirection,
    words_per_element: usize,
    gens: Vec<i32>,
    scope_kills: Vec<i32>,
    action_kills: Vec<i32>,
    on_entry: Vec<i32>,
    cfg_table: FxHashMap<AnyRsElement, Vec<CFGNode>>,
}

impl<O: DataFlowOperator> DataFlowContext<O> {
    const BITS_PER_INT: usize = 32;

    pub fn new(
        db: &RoverDb,
        cfg: Arc<ControlFlowGraph>,
        oper: O,
        bits_per_element: usize,
        flow_direction: FlowDirection,
    ) -> DataFlowContext<O> {
        let words_per_element = bits_per_element.div_ceil(Self::BITS_PER_INT);
        let size = cfg.graph.nodes_count() * words_per_element;
        let cfg_table = cfg.build_local_index(db);
        let on_entry = vec![oper.neutral_element(); size];
        DataFlowContext {
            cfg,
            oper,
            bits_per_element,
            flow_direction,
            words_per_element,
            gens: vec![0; size],
            scope_kills: vec![0; size],
            action_kills: vec![0; size],
            on_entry,
            cfg_table,
        }
    }

    fn get_cfg_nodes(&self, element: &AnyRsElement) -> &[CFGNode] {
        self.cfg_table.get(element).map_or(&[], Vec::as_slice)
    }

    fn has_bit_set_for_element(&self, element: &AnyRsElement) -> bool {
        self.cfg_table.contains_key(element)
    }

    fn get_range(&self, node: CFGNode) -> Range<usize> {
        let start = node * self.words_per_element;
        start..start + self.words_per_element
    }

    fn set_bit(words: &mut [i32], bit: usize) -> bool {
        let word = bit / Self::BITS_PER_INT;
        let bit_mask = 1i32 << (bit % Self::BITS_PER_INT);
        let old_value = words[word];
        let new_value = old_value | bit_mask;
        words[word] = new_value;
        old_value != new_value
    }

    pub fn add_gen(&mut self, element: &AnyRsElement, bit: usize) {
        let nodes = self.cfg_table.get(element).map_or(&[][..], Vec::as_slice);
        for &node in nodes {
            let range = self.get_range(node);
            Self::set_bit(&mut self.gens[range], bit);
        }
    }

    pub fn add_kill(&mut self, kind: KillFrom, element: &AnyRsElement, bit: usize) {
        let nodes = self.cfg_table.get(element).map_or(&[][..], Vec::as_slice);
        for &node in nodes {
            let range = self.get_range(node);
            match kind {
                KillFrom::ScopeEnd => Self::set_bit(&mut self.scope_kills[range], bit),
                KillFrom::Execution => Self::set_bit(&mut self.action_kills[range], bit),
            };
        }
    }

    pub fn apply_gen_kill(&self, node: CFGNode, bits: &[i32]) -> Vec<i32> {
        let range = self.get_range(node);
        let mut result = bits.to_vec();
        Union.bitwise(&mut result, &self.gens[range.clone()]);
        Subtract.bitwise(&mut result, &self.action_kills[range.clone()]);
        Subtract.bitwise(&mut result, &self.scope_kills[range]);
        result
    }

    pub fn each_bit_on_entry(
        &self,
        element: &AnyRsElement,
        mut predicate: impl FnMut(usize) -> bool,
    ) -> bool {
        if !self.has_bit_set_for_element(element) {
            return true;
        }
        self.get_cfg_nodes(element)
            .iter()
            .all(|&node| self.each_bit_for_node(EntryOrExit::Entry, node, &mut predicate))
    }

    fn each_bit_for_node(
        &self,
        e: EntryOrExit,
        node: CFGNode,
        predicate: &mut impl FnMut(usize) -> bool,
    ) -> bool {
        if self.bits_per_element == 0 {
            return true;
        }

        let on_entry = &self.on_entry[self.get_range(node)];
        match e {
            EntryOrExit::Entry => self.each_bit(on_entry, predicate),
            EntryOrExit::Exit => self.each_bit(&self.apply_gen_kill(node, on_entry), predicate),
        }
    }

    pub fn each_gen_bit(
        &self,
        element: &AnyRsElement,
        mut predicate: impl FnMut(usize) -> bool,
    ) -> bool {
        if !self.has_bit_set_for_element(element) || self.bits_per_element == 0 {
            return true;
        }
        self.get_cfg_nodes(element)
            .iter()
            .all(|&node| self.each_bit(&self.gens[self.get_range(node)], &mut predicate))
    }

    fn each_bit(&self, words: &[i32], predicate: &mut impl FnMut(usize) -> bool) -> bool {
        for (index, &word) in words.iter().enumerate() {
            if word == 0 {
                continue;
            }
            let base_index = index * Self::BITS_PER_INT;
            for offset in 0..Self::BITS_PER_INT {
                if word & (1i32 << offset) != 0 {
                    let bit_index = base_index + offset;
                    if bit_index >= self.bits_per_element {
                        return true;
                    } else if !predicate(bit_index) {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub fn add_kills_from_flow_exits(&mut self) {
        if self.bits_per_element == 0 {
            return;
        }

        let cfg = Arc::clone(&self.cfg);
        cfg.graph.for_each_edge(|edge| {
            let flow_exit_range = self.get_range(edge.source);
            let mut kills = self.scope_kills[flow_exit_range.clone()].to_vec();

            let mut changed = false;
            for element in &edge.data.exiting_scopes {
                let Some(cfg_nodes) = self.cfg_table.get(element) else {
                    continue;
                };
                for &node in cfg_nodes {
                    let node_kills = &self.scope_kills[self.get_range(node)];
                    changed |= Union.bitwise(&mut kills, node_kills);
                }
            }
            if changed {
                self.scope_kills[flow_exit_range].copy_from_slice(&kills);
            }
        });
    }

    pub fn propagate(&mut self) {
        if self.bits_per_element == 0 {
            return;
        }

        let cfg = Arc::clone(&self.cfg);
        let flow_direction = self.flow_direction;
        let mut ordered_nodes: Vec<CFGNode> = cfg
            .graph
            .nodes_in_post_order(cfg.entry, Direction::Outgoing)
            .iter()
            .map(|node| node.index)
            .collect();
        if flow_direction == FlowDirection::Forward {
            // walking in reverse post-order
            ordered_nodes.reverse();
        }

        let mut propagation_context = PropagationContext::new(self, true, flow_direction);
        while propagation_context.changed {
            propagation_context.changed = false;
            propagation_context.walk_cfg(&ordered_nodes);
        }
    }
}

struct PropagationContext<'a, O: DataFlowOperator> {
    data_flow_context: &'a mut DataFlowContext<O>,
    changed: bool,
    flow_direction: FlowDirection,
}

impl<'a, O: DataFlowOperator> PropagationContext<'a, O> {
    fn new(
        data_flow_context: &'a mut DataFlowContext<O>,
        changed: bool,
        flow_direction: FlowDirection,
    ) -> Self {
        PropagationContext {
            data_flow_context,
            changed,
            flow_direction,
        }
    }

    fn walk_cfg(&mut self, ordered_nodes: &[CFGNode]) {
        for &node in ordered_nodes {
            let context = &*self.data_flow_context;
            let on_entry = &context.on_entry[context.get_range(node)];
            let result = context.apply_gen_kill(node, on_entry);
            match self.flow_direction {
                FlowDirection::Forward => {
                    self.propagate_bits_into_graph_successors_of(&result, node)
                }
                FlowDirection::Backward => {
                    self.propagate_bits_into_graph_predecessors_of(&result, node)
                }
            }
        }
    }

    fn propagate_bits_into_graph_successors_of(&mut self, pred_bits: &[i32], node: CFGNode) {
        let cfg = Arc::clone(&self.data_flow_context.cfg);
        for edge in cfg.graph.outgoing_edges(node) {
            self.propagate_bits_into_entry_set_for(pred_bits, edge.target);
        }
    }

    fn propagate_bits_into_graph_predecessors_of(&mut self, pred_bits: &[i32], node: CFGNode) {
        let cfg = Arc::clone(&self.data_flow_context.cfg);
        for edge in cfg.graph.incoming_edges(node) {
            self.propagate_bits_into_entry_set_for(pred_bits, edge.source);
        }
    }

    fn propagate_bits_into_entry_set_for(&mut self, pred_bits: &[i32], node: CFGNode) {
        let context = &mut *self.data_flow_context;
        let range = context.get_range(node);
        if context
            .oper
            .bitwise(&mut context.on_entry[range], pred_bits)
        {
            self.changed = true;
        }
    }
}

pub trait BitwiseOperator {
    fn join(&self, succ: i32, pred: i32) -> i32;

    fn bitwise(&self, out_bits: &mut [i32], in_bits: &[i32]) -> bool {
        let mut changed = false;
        for (out_bit, &in_bit) in out_bits.iter_mut().zip(in_bits) {
            let new_value = self.join(*out_bit, in_bit);
            changed |= *out_bit != new_value;
            *out_bit = new_value;
        }
        changed
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Union;

impl BitwiseOperator for Union {
    fn join(&self, succ: i32, pred: i32) -> i32 {
        succ | pred
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Subtract;

impl BitwiseOperator for Subtract {
    fn join(&self, succ: i32, pred: i32) -> i32 {
        succ & !pred
    }
}

pub trait DataFlowOperator: BitwiseOperator {
    fn initial_value(&self) -> bool;

    fn neutral_element(&self) -> i32 {
        if self.initial_value() { i32::MAX } else { 0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KillFrom {
    /// e.g. a kill associated with the end of the scope of a variable declaration `let x;`
    ScopeEnd,
    /// e.g. a kill associated with an assignment statement `x = expr;`
    Execution,
}
