//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/dfa/DataFlow.kt

use std::ops::Range;
use std::sync::Arc;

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
        todo!()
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
        todo!()
    }

    pub fn add_gen(&mut self, element: &AnyRsElement, bit: usize) {
        todo!()
    }

    pub fn add_kill(&mut self, kind: KillFrom, element: &AnyRsElement, bit: usize) {
        todo!()
    }

    pub fn apply_gen_kill(&self, node: CFGNode, bits: &[i32]) -> Vec<i32> {
        todo!()
    }

    pub fn each_bit_on_entry(
        &self,
        element: &AnyRsElement,
        predicate: impl FnMut(usize) -> bool,
    ) -> bool {
        todo!()
    }

    fn each_bit_for_node(
        &self,
        e: EntryOrExit,
        node: CFGNode,
        predicate: &mut impl FnMut(usize) -> bool,
    ) -> bool {
        todo!()
    }

    pub fn each_gen_bit(
        &self,
        element: &AnyRsElement,
        predicate: impl FnMut(usize) -> bool,
    ) -> bool {
        todo!()
    }

    fn each_bit(&self, words: &[i32], predicate: &mut impl FnMut(usize) -> bool) -> bool {
        todo!()
    }

    pub fn add_kills_from_flow_exits(&mut self) {
        todo!()
    }

    pub fn propagate(&mut self) {
        todo!()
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
        todo!()
    }

    fn propagate_bits_into_graph_successors_of(&mut self, pred_bits: &[i32], node: CFGNode) {
        todo!()
    }

    fn propagate_bits_into_graph_predecessors_of(&mut self, pred_bits: &[i32], node: CFGNode) {
        todo!()
    }

    fn propagate_bits_into_entry_set_for(&mut self, pred_bits: &[i32], node: CFGNode) {
        todo!()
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
