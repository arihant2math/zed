//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/macros/decl/MacroGraphWalker.kt

use rover_syntax::builder::{Marker, PsiBuilder};
use rover_syntax::parser::create_adapted_rust_psi_builder;

use super::fragment_kind::FragmentKind;
use super::macro_graph::MacroGraph;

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
        todo!()
    }

    pub fn run(mut self) -> Vec<FragmentDescriptor> {
        todo!()
    }

    fn process_matcher(&mut self) {
        todo!()
    }
}
