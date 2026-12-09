//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/decl/MacroGraphWalker.kt

use rover_base::text::TextSize;
use rover_syntax::builder::{Marker, PsiBuilder};
use rover_syntax::parser::create_adapted_rust_psi_builder;

use super::decl_macro_expander::DeclMacroExpanderExt;
use super::fragment_kind::FragmentKind;
use super::macro_graph::{MGNodeData, MacroGraph};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Status {
    Active,
    Dead,
    Finished,
}

/// A fragment of a macro call body that can be parsed as a fragment of the given `kind` and
/// contains the caret.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FragmentDescriptor {
    pub fragment_text: String,
    pub caret_offset_in_fragment: i32,
    pub kind: FragmentKind,
}

/// A walker state: the graph node to process, the builder position to roll back to (if any)
/// and the descriptor found so far.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct State {
    pub position: usize,
    pub marker: Option<Marker>,
    pub descriptor: Option<FragmentDescriptor>,
}

/// Walks the `graph` along with the macro `call_body` and determines possible
/// [`FragmentKind`]s for the given `caret_offset`.
pub struct MacroGraphWalker<'a> {
    graph: &'a MacroGraph,
    call_body: &'a str,
    caret_offset: u32,
    builder: PsiBuilder,
    process_stack: Vec<State>,
    position: usize,
    status: Status,
    descriptor: Option<FragmentDescriptor>,
    result: Vec<FragmentDescriptor>,
}

impl<'a> MacroGraphWalker<'a> {
    pub fn new(
        graph: &'a MacroGraph,
        call_body: &'a str,
        caret_offset: u32,
    ) -> MacroGraphWalker<'a> {
        let mut builder = create_adapted_rust_psi_builder(call_body);
        // Skips leading whitespace
        builder.eof();
        MacroGraphWalker {
            graph,
            call_body,
            caret_offset,
            builder,
            process_stack: Vec::new(),
            position: 0,
            status: Status::Active,
            descriptor: None,
            result: Vec::new(),
        }
    }

    fn rollback_to_state(&mut self, state: State) {
        self.position = state.position;
        if let Some(marker) = state.marker {
            marker.rollback_to(&mut self.builder);
        }
        self.descriptor = state.descriptor;
    }

    pub fn run(mut self) -> Vec<FragmentDescriptor> {
        let marker = self.builder.mark();
        self.process_stack.push(State {
            position: self.position,
            marker: Some(marker),
            descriptor: self.descriptor.clone(),
        });

        while let Some(state) = self.process_stack.pop() {
            self.status = Status::Active;
            self.rollback_to_state(state);

            self.process_matcher();

            match self.status {
                Status::Active => {
                    let graph = self.graph;
                    let next_nodes: Vec<usize> = graph
                        .outgoing_edges(self.position)
                        .map(|edge| edge.target)
                        .collect();

                    if let [node] = next_nodes[..] {
                        // The state is processed in the next iteration, so the lexer needs no rollback
                        self.process_stack.push(State {
                            position: node,
                            marker: None,
                            descriptor: self.descriptor.clone(),
                        });
                    } else {
                        for node in next_nodes {
                            let marker = self.builder.mark();
                            self.process_stack.push(State {
                                position: node,
                                marker: Some(marker),
                                descriptor: self.descriptor.clone(),
                            });
                        }
                    }
                }
                Status::Dead => self.descriptor = None,
                Status::Finished => {
                    if let Some(descriptor) = &self.descriptor {
                        self.result.push(descriptor.clone());
                    }
                }
            }
        }

        self.result
    }

    fn process_matcher(&mut self) {
        let graph = self.graph;
        match &graph.get_node(self.position).data {
            MGNodeData::Literal(value) => {
                if !self.builder.is_same_token(value) {
                    self.status = Status::Dead;
                }
            }
            MGNodeData::Fragment(kind) => {
                let fragment_start = self.builder.current_offset();
                if kind.parse(&mut self.builder) {
                    if self.descriptor.is_none() {
                        let range_end = self.builder.current_offset() + TextSize::new(1);
                        let caret = TextSize::new(self.caret_offset);
                        let contains = fragment_start <= caret && caret < range_end;
                        if contains || self.builder.eof() {
                            let fragment_end = u32::from(self.builder.current_offset())
                                .min(self.call_body.len() as u32);
                            let fragment_start = u32::from(fragment_start);
                            self.descriptor = Some(FragmentDescriptor {
                                fragment_text: self.call_body
                                    [fragment_start as usize..fragment_end as usize]
                                    .to_owned(),
                                caret_offset_in_fragment: self.caret_offset as i32
                                    - fragment_start as i32,
                                kind: *kind,
                            });
                        }
                    }
                } else {
                    self.status = Status::Dead;
                }
            }
            MGNodeData::End => {
                self.status = if self.builder.eof() {
                    Status::Finished
                } else {
                    Status::Dead
                };
            }
            MGNodeData::Start | MGNodeData::BranchStart | MGNodeData::BranchEnd => {}
        }
        if self.status == Status::Active && self.builder.eof() {
            self.status = Status::Finished;
        }
    }
}
