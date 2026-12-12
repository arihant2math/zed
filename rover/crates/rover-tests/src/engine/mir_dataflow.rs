//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/mir/dataflow/impls/MirDataflowTestBase.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/mir/dataflow/impls/MaybeUninitializedPlacesTest.kt
//! Ported from intellij-rust: src/test/kotlin/org/rust/lang/core/mir/dataflow/impls/BorrowsTest.kt

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_core::mir::dataflow::framework::{Analysis, BitSet, BorrowSet, Results, ResultsVisitor};
use rover_core::mir::dataflow::impls::{Borrows, MaybeUninitializedPlaces};
use rover_core::mir::dataflow::move_::MoveData;
use rover_core::mir::schemas::impls::{MirBasicBlockImpl, MirBodyImpl};
use rover_core::mir::schemas::{MirBody, MirLocation, MirStatement, MirTerminator};
use rover_core::psi::element::{AnyRsItemElement, PsiElement};
use rover_db::RoverDb;
use rover_test_harness::hooks::{HookResult, MirDataflowAnalysis};
use rustc_hash::FxHashMap;

use super::mir_pretty_printer::{CommentSupplier, MirPrettyPrinter, build_fn_body};

/// The MIR of `fn_name` with the fixpoint of `analysis` in the comments, like
/// `MirDataflowTestBase.doTest`.
pub fn mir_dataflow_dump(
    db: &RoverDb,
    file: FileId,
    fn_name: &str,
    analysis: MirDataflowAnalysis,
) -> HookResult<String> {
    let body = build_fn_body(db, file, fn_name)?;
    let comments = match analysis {
        MirDataflowAnalysis::MaybeUninitializedPlaces => {
            let move_data = Arc::new(MoveData::gather_moves(db, &body));
            let analysis = MaybeUninitializedPlaces::new(db, move_data);
            let results = analysis.into_engine(&body).iterate_to_fix_point();
            DataflowStateCommentSupplier::new(&body, &results, &BitSetFormat)
        }
        MirDataflowAnalysis::Borrows => {
            let move_data = MoveData::gather_moves(db, &body);
            let locals_are_invalidated_at_exit = matches!(
                body.source_element()
                    .ancestor_or_self::<AnyRsItemElement>(db),
                Some(AnyRsItemElement::Function(_))
            );
            let borrow_set = BorrowSet::build(&body, locals_are_invalidated_at_exit, &move_data);
            let analysis = Borrows::new(Arc::new(borrow_set), FxHashMap::default());
            let results = analysis.into_engine(&body).iterate_to_fix_point();
            DataflowStateCommentSupplier::new(&body, &results, &BitSetFormat)
        }
    };
    Ok(MirPrettyPrinter::new(db, "src/", &body, &comments).print())
}

/// How a test renders the states of its analysis.
trait StateFormat<Domain> {
    fn format_state(&self, state: &Domain) -> String;
    fn format_state_diff(&self, old_state: &Domain, new_state: &Domain) -> Option<String>;
}

/// `{_0, _3}` for states and `+_1, -_0` for their changes.
struct BitSetFormat;

impl StateFormat<BitSet> for BitSetFormat {
    fn format_state(&self, state: &BitSet) -> String {
        let bits: Vec<String> = state.iter().map(|bit| format!("_{bit}")).collect();
        format!("{{{}}}", bits.join(", "))
    }

    fn format_state_diff(&self, old_state: &BitSet, new_state: &BitSet) -> Option<String> {
        let adds = new_state
            .iter()
            .filter(|&bit| !old_state.get(bit))
            .map(|bit| format!("+_{bit}"));
        let rems = old_state
            .iter()
            .filter(|&bit| !new_state.get(bit))
            .map(|bit| format!("-_{bit}"));
        let diff: Vec<String> = adds.chain(rems).collect();
        (!diff.is_empty()).then(|| diff.join(", "))
    }
}

/// The state on entry to and exit from each block, and the state changes of each statement and
/// terminator, keyed by block index and statement index.
#[derive(Default)]
struct DataflowStateCommentSupplier {
    block_entry_states: FxHashMap<usize, String>,
    block_exit_states: FxHashMap<usize, String>,
    state_diffs: FxHashMap<(usize, usize), String>,
}

impl DataflowStateCommentSupplier {
    fn new<Domain>(
        body: &MirBodyImpl,
        results: &Results<'_, Domain>,
        format: &dyn StateFormat<Domain>,
    ) -> DataflowStateCommentSupplier {
        let mut supplier = DataflowStateCommentSupplier::default();
        let direction = results.analysis.direction();
        for block in body.basic_blocks() {
            let block_entry_state = &results.block_states[block.index()];
            let mut collector = StateDiffCollector {
                analysis: results.analysis,
                format,
                prev_state: results.analysis.copy_state(block_entry_state),
                state_diffs: &mut supplier.state_diffs,
            };
            direction.visit_results_in_block(block, results, &mut collector);
            let block_exit_state = format.format_state(&collector.prev_state);
            supplier
                .block_entry_states
                .insert(block.index(), format.format_state(block_entry_state));
            supplier
                .block_exit_states
                .insert(block.index(), block_exit_state);
        }
        supplier
    }

    fn state_diff(&self, location: &MirLocation) -> Option<String> {
        self.state_diffs
            .get(&(location.block.index(), location.statement_index))
            .cloned()
    }
}

impl CommentSupplier for DataflowStateCommentSupplier {
    fn block_start_comment(&self, block: &MirBasicBlockImpl) -> Option<String> {
        self.block_entry_states.get(&block.index()).cloned()
    }

    fn block_end_comment(&self, block: &MirBasicBlockImpl) -> Option<String> {
        self.block_exit_states.get(&block.index()).cloned()
    }

    fn statement_comment(&self, _stmt: &MirStatement, location: &MirLocation) -> Option<String> {
        self.state_diff(location)
    }

    fn terminator_comment(
        &self,
        _terminator: &MirTerminator,
        location: &MirLocation,
    ) -> Option<String> {
        self.state_diff(location)
    }
}

struct StateDiffCollector<'a, Domain> {
    analysis: &'a dyn Analysis<Domain>,
    format: &'a dyn StateFormat<Domain>,
    prev_state: Domain,
    state_diffs: &'a mut FxHashMap<(usize, usize), String>,
}

impl<Domain> StateDiffCollector<'_, Domain> {
    fn record(&mut self, state: &Domain, location: &MirLocation) {
        if let Some(diff) = self.format.format_state_diff(&self.prev_state, state) {
            self.state_diffs
                .insert((location.block.index(), location.statement_index), diff);
        }
        self.prev_state = self.analysis.copy_state(state);
    }
}

impl<Domain> ResultsVisitor<Domain> for StateDiffCollector<'_, Domain> {
    fn visit_statement_after_primary_effect(
        &mut self,
        state: &Domain,
        _statement: &MirStatement,
        location: &MirLocation,
    ) {
        self.record(state, location);
    }

    fn visit_terminator_after_primary_effect(
        &mut self,
        state: &Domain,
        _terminator: &MirTerminator<MirBasicBlockImpl>,
        location: &MirLocation,
    ) {
        self.record(state, location);
    }
}
