//! Data flow analysis, as checked by `RsControlFlowGraphTest`, `RsMemoryCategorizationTest`
//! and `RsLivenessTest`.

use std::sync::Arc;

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::dfa::{Categorization, Cmt, ControlFlowGraph, InteriorKind, MutabilityCategory};
use rover_core::psi::element::{AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode};
use rover_core::psi::ext::RsFunctionExt;
use rover_core::psi::rs_file::RsFile;
use rover_core::types::extensions::{ExtensionsRsExprExt, ExtensionsRsInferenceContextOwnerExt};
use rover_core::types::regions::get_region_scope_tree;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsExprStmt, RsFunction, RsPathExpr};
use rover_test_harness::hooks::{
    CategorizationKind, CmtInfo, HookError, HookResult, LivenessAtPathExpr, LivenessElement,
    MutabilityCategoryKind,
};

use super::resolve::{element_at_marker, innermost_at};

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

/// The memory categorization of the innermost expression containing `offset`.
pub fn expr_cmt_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
) -> HookResult<Option<Option<CmtInfo>>> {
    let Some(node) = innermost_at(db, file, offset, |node| {
        PsiNode::<RsExpr>::from_psi_node(node.clone()).is_some()
    })?
    else {
        return Ok(None);
    };
    let expr = PsiNode::<RsExpr>::from_psi_node(node).expect("invariant: checked above");
    Ok(Some(expr.cmt(db).as_ref().map(cmt_info)))
}

fn cmt_info(cmt: &Cmt) -> CmtInfo {
    let category = cmt.category.as_ref().map(|it| match it {
        Categorization::Rvalue { .. } => CategorizationKind::Rvalue,
        Categorization::StaticItem => CategorizationKind::StaticItem,
        Categorization::Local { .. } => CategorizationKind::Local,
        Categorization::Deref { .. } => CategorizationKind::Deref,
        Categorization::Interior(interior) => match interior.kind {
            InteriorKind::Field { .. } => CategorizationKind::Field,
            InteriorKind::Index => CategorizationKind::Index,
            InteriorKind::Pattern(_) => CategorizationKind::Pattern,
        },
        Categorization::Downcast { .. } => CategorizationKind::Downcast,
    });
    let mutability_category = match cmt.mutability_category {
        MutabilityCategory::Immutable => MutabilityCategoryKind::Immutable,
        MutabilityCategory::Declared => MutabilityCategoryKind::Declared,
        MutabilityCategory::Inherited => MutabilityCategoryKind::Inherited,
    };
    CmtInfo {
        category,
        mutability_category,
    }
}

/// The path expression at `offset` and the last usages of the bindings of the function
/// containing it.
pub fn liveness_at_path_expr(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
) -> HookResult<Option<LivenessAtPathExpr>> {
    let Some(node) = element_at_marker(db, file, offset, false, |node| {
        PsiNode::<RsPathExpr>::from_psi_node(node.clone()).is_some()
    })?
    else {
        return Ok(None);
    };
    let path_expr = PsiNode::<RsPathExpr>::from_psi_node(node).expect("invariant: checked above");
    let function = path_expr
        .ancestor_strict::<PsiNode<RsFunction>>(db)
        .ok_or_else(|| HookError::Failed("the path expression is not in a function".to_owned()))?;
    let last_usages = AnyRsInferenceContextOwner::from(function)
        .liveness(db)
        .map(|liveness| {
            liveness
                .last_usages
                .values()
                .map(|usages| usages.iter().map(|it| liveness_element(db, it)).collect())
                .collect()
        });
    Ok(Some(LivenessAtPathExpr {
        path_expr: liveness_element(db, &path_expr),
        last_usages,
    }))
}

fn liveness_element(db: &RoverDb, element: &impl PsiElement) -> LivenessElement {
    LivenessElement {
        kind: element.kind(),
        range: element.text_range(),
        expr_stmt_text: element
            .ancestor_or_self::<PsiNode<RsExprStmt>>(db)
            .map(|it| it.text(db)),
    }
}
