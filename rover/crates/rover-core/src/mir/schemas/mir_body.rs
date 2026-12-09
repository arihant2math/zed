//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/mir/schemas/MirBody.kt

use indexmap::{IndexMap, IndexSet};

use crate::mir::schemas::{
    MirBasicBlock, MirLocal, MirSourceScope, MirSpan, MirStatementKind, MirVarDebugInfo,
};
use crate::mir::with_index::WithIndex;
use crate::psi::element::AnyRsElement;

pub trait MirBody {
    type BasicBlock: MirBasicBlock;

    fn source_element(&self) -> &AnyRsElement;

    fn basic_blocks(&self) -> &[Self::BasicBlock];

    fn local_decls(&self) -> &[MirLocal];

    fn span(&self) -> &MirSpan;

    fn source_scopes(&self) -> &[MirSourceScope];

    fn arg_count(&self) -> usize;

    fn var_debug_info(&self) -> &[MirVarDebugInfo];

    fn start_block(&self) -> &Self::BasicBlock {
        self.basic_blocks()
            .first()
            .expect("invariant: a MIR body has a start block")
    }

    fn outermost_scope(&self) -> &MirSourceScope {
        self.source_scopes()
            .first()
            .expect("invariant: a MIR body has an outermost scope")
    }

    fn return_local(&self) -> &MirLocal {
        self.local_decls()
            .first()
            .expect("invariant: a MIR body has a return local")
    }

    fn source_scopes_tree(&self) -> IndexMap<MirSourceScope, Vec<MirSourceScope>> {
        let mut tree: IndexMap<MirSourceScope, Vec<MirSourceScope>> = IndexMap::new();
        for scope in self.source_scopes() {
            if let Some(parent) = &scope.parent_scope {
                tree.entry((**parent).clone())
                    .or_default()
                    .push(scope.clone());
            }
        }
        tree
    }

    fn args(&self) -> &[MirLocal] {
        &self.local_decls()[1..self.arg_count() + 1]
    }

    fn return_place(&self) -> &MirLocal {
        self.return_local()
    }

    fn always_storage_live_locals(&self) -> IndexSet<MirLocal> {
        let mut locals: IndexSet<MirLocal> = self.local_decls().iter().cloned().collect();
        for block in self.basic_blocks() {
            for statement in block.statements() {
                match &statement.kind {
                    MirStatementKind::StorageDead { local }
                    | MirStatementKind::StorageLive { local } => {
                        locals.shift_remove(local);
                    }
                    _ => {}
                }
            }
        }
        locals
    }

    fn get_basic_blocks_predecessors(&self) -> BasicBlocksPredecessors<Self::BasicBlock> {
        let mut predecessors = vec![Vec::new(); self.basic_blocks().len()];
        for block in self.basic_blocks() {
            for successor in block.terminator().successors() {
                predecessors[successor.index()].push(block.clone());
            }
        }
        BasicBlocksPredecessors::new(predecessors)
    }
}

#[derive(Debug, Clone)]
pub struct BasicBlocksPredecessors<BB> {
    predecessors: Vec<Vec<BB>>,
}

impl<BB: WithIndex> BasicBlocksPredecessors<BB> {
    pub fn new(predecessors: Vec<Vec<BB>>) -> BasicBlocksPredecessors<BB> {
        BasicBlocksPredecessors { predecessors }
    }

    pub fn get(&self, block: &BB) -> &[BB] {
        &self.predecessors[block.index()]
    }
}
