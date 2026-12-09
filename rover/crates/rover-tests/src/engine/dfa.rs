//! Data flow analysis, as checked by `RsControlFlowGraphTest`.

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_core::dfa::ControlFlowGraph;
use rover_core::psi::element::{AnyRsInferenceContextOwner, PsiElement, PsiNode};
use rover_core::psi::ext::RsFunctionExt;
use rover_core::psi::rs_file::RsFile;
use rover_core::types::regions::get_region_scope_tree;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;
use rover_test_harness::hooks::{HookError, HookResult};

/// The control flow graph of the first function of `file`, built with its region scope tree,
/// in the DOT language.
pub fn control_flow_graph_dot(db: &RoverDb, file: FileId) -> HookResult<Option<String>> {
    let rs_file = RsFile::from_file_id(db, file)
        .ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))?;
    let Some(function) = rs_file
        .psi_node()
        .upcast()
        .descendant_of_type_strict::<PsiNode<RsFunction>>(db)
    else {
        return Ok(None);
    };
    let body = function
        .block(db)
        .ok_or_else(|| HookError::Failed("the function has no body".to_owned()))?;
    let region_scope_tree = get_region_scope_tree(db, &AnyRsInferenceContextOwner::from(function));
    let cfg = ControlFlowGraph::build_for(db, &body, Arc::new(region_scope_tree));
    Ok(Some(cfg.graph.create_dot_description()))
}
