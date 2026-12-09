//! Type inference, as checked by `RsTypificationTestBase`.

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::macros::rs_expanded_element::{AnyRsExpandedElement, RsExpandedElement};
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{
    AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{PsiElementExt, RsMacroCallExt};
use rover_core::psi::rs_file::RsFile;
use rover_core::types::extensions::{
    ExtensionsPsiElementExt, ExtensionsRsExprExt, ExtensionsRsInferenceContextOwnerExt,
};
use rover_core::utils::rs_diagnostic::Severity;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsMacroCall};
use rustc_hash::FxHashSet;

use super::resolve::innermost_at;
use rover_test_harness::hooks::{HookError, HookResult};

const BUILTIN_MACRO_NAMES: &[&str] = &[
    "env",
    "option_env",
    "concat",
    "line",
    "column",
    "file",
    "stringify",
    "module_path",
    "cfg",
];

fn rs_file(db: &RoverDb, file: FileId) -> HookResult<RsFile> {
    RsFile::from_file_id(db, file).ok_or_else(|| HookError::Failed("not a Rust file".to_owned()))
}

/// The 0-based line of an offset, `PsiElement.lineNumber`.
fn line_number(db: &RoverDb, file: FileId, offset: TextSize) -> u32 {
    db.line_index(file)
        .map_or(0, |index| index.line_col(offset).map_or(0, |it| it.line))
}

/// `expr.type.render(skipUnchangedDefaultGenericArguments = false, useAliasNames = false)` of
/// the innermost expression at `offset`.
pub fn expr_type_at(db: &RoverDb, file: FileId, offset: TextSize) -> HookResult<Option<String>> {
    let Some(expr) = innermost_at(db, file, offset, |it| {
        PsiNode::<RsExpr>::from_psi_node(it.clone()).is_some()
    })?
    else {
        return Ok(None);
    };
    let expr = PsiNode::<RsExpr>::from_psi_node(expr).expect("invariant: checked above");
    let ty = expr.type_(db);
    Ok(Some(ty.render(
        db,
        None,
        usize::MAX,
        "<unknown>",
        "<anonymous>",
        "'<unknown>",
        "<unknown>",
        "{integer}",
        "{float}",
        &FxHashSet::default(),
        true,
        false,
        false,
        false,
    )))
}

/// The error diagnostics of the inference results of all inference context owners of a file.
pub fn inference_errors(db: &RoverDb, file: FileId) -> HookResult<Vec<String>> {
    let rs_file = rs_file(db, file)?;
    let owners: Vec<AnyRsInferenceContextOwner> =
        rs_file.psi_node().upcast().descendants_of_type(db);
    let mut errors = Vec::new();
    for owner in owners {
        for diagnostic in &owner.self_inference_result(db).diagnostics {
            let prepared = diagnostic.prepare(db);
            if prepared.severity != Severity::Error {
                continue;
            }
            let element = PsiNode::<RsNode>::from_file_ptr(db, file, diagnostic.element.ptr);
            let (text, line) = match &element {
                Some(element) => (
                    element.text(db),
                    line_number(db, file, element.text_range().start()),
                ),
                None => (String::new(), 0),
            };
            errors.push(format!(
                "At `{text}` (line {line}) {} {} | {}",
                prepared.error_code.map_or("null", |it| it.code()),
                prepared.header,
                prepared.description
            ));
        }
    }
    Ok(errors)
}

/// The expressions of a file (and its macro expansions) the inference did not assign a type,
/// except for the expansions of builtin macros.
pub fn untypified_expressions(db: &RoverDb, file: FileId) -> HookResult<Vec<String>> {
    let rs_file = rs_file(db, file)?;
    let exprs: Vec<PsiNode<RsExpr>> = rs_file
        .psi_node()
        .upcast()
        .descendants_with_macros_of_type(db);
    let mut result = Vec::new();
    for expr in exprs {
        let Some(inference) = expr.inference(db) else {
            continue;
        };
        if inference.is_expr_type_inferred(&expr) {
            continue;
        }
        let from_builtin_macro = AnyRsExpandedElement::from_psi_node(expr.upcast())
            .and_then(|it| it.expanded_from(db))
            .and_then(|call| call.cast::<PsiNode<RsMacroCall>>())
            .is_some_and(|call| BUILTIN_MACRO_NAMES.contains(&call.macro_name(db).as_str()));
        if from_builtin_macro {
            continue;
        }
        result.push(expr.text(db));
    }
    Ok(result)
}
