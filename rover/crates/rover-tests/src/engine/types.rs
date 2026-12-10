//! Type inference, as checked by `RsTypificationTestBase`.

use rover_base::ids::FileId;
use rover_base::text::TextSize;
use rover_core::macros::rs_expanded_element::{AnyRsExpandedElement, RsExpandedElement};
use rover_core::presentation::rs_psi_renderer::{
    PsiRenderingOptions, PsiSubstitutingPsiRenderer, RsPsiRendererExt,
};
use rover_core::presentation::type_rendering::TypeRenderingExt;
use rover_core::psi::element::{
    AnyRsElement, AnyRsInferenceContextOwner, FromPsiNode, PsiElement, PsiNode, RsNode,
};
use rover_core::psi::ext::{
    AnyRsGenericDeclaration, PsiElementExt, RsMacroCallExt, RsNamedElement, RsReferenceElement,
};
use rover_core::psi::rs_file::RsFile;
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_core::resolve::ImplLookup;
use rover_core::resolve::ref_::path_psi_subst;
use rover_core::types::extensions::{
    ExtensionsPsiElementExt, ExtensionsRsExprExt, ExtensionsRsInferenceContextOwnerExt,
    ExtensionsRsStructLiteralFieldExt, ExtensionsRsTypeReferenceExt,
};
use rover_core::types::infer::fold::FoldExt;
use rover_core::types::infer::needs_drop::NeedsDropExt as _;
use rover_core::types::infer::type_inference::{self, Adjustment};
use rover_core::types::regions::region::Region;
use rover_core::types::ty::{Mutability, Ty, TyKind};
use rover_core::utils::evaluation::ThreeValuedLogic;
use rover_core::utils::rs_diagnostic::Severity;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsExpr, RsMacroCall, RsPathType, RsStructLiteralField, RsTypeReference,
};
use rustc_hash::FxHashSet;

use super::resolve::{element_at_marker, innermost_at};
use rover_test_harness::hooks::{
    AdjustedElement, AdjustmentInfo, AdjustmentKind, HookError, HookResult, TypeReferenceTypes,
    TypeRenderMode,
};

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

/// `ty.toString()`: the rendering without alias names and with all default generic arguments.
pub(crate) fn render(db: &RoverDb, ty: &Ty) -> String {
    ty.render(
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
    )
}

/// The type of the innermost expression at `offset`.
pub fn expr_type_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    follow_macro_expansions: bool,
) -> HookResult<Option<String>> {
    let expr = element_at_marker(db, file, offset, follow_macro_expansions, |it| {
        PsiNode::<RsExpr>::from_psi_node(it.clone()).is_some()
    })?;
    let Some(expr) = expr else {
        return Ok(None);
    };
    let expr = PsiNode::<RsExpr>::from_psi_node(expr).expect("invariant: checked above");
    Ok(Some(render(db, &expr.type_(db))))
}

/// `RsExpr.type.shortPresentableText` of the innermost expression at `offset`.
pub fn expr_short_type_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
) -> HookResult<Option<String>> {
    let expr = element_at_marker(db, file, offset, false, |it| {
        PsiNode::<RsExpr>::from_psi_node(it.clone()).is_some()
    })?;
    Ok(expr.map(|expr| {
        PsiNode::<RsExpr>::from_psi_node(expr)
            .expect("invariant: checked above")
            .type_(db)
            .short_presentable_text(db)
    }))
}

/// The adjustments of the innermost expression or struct literal field at `offset`.
pub fn adjustments_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    element: AdjustedElement,
) -> HookResult<Option<Vec<AdjustmentInfo>>> {
    let accept = |node: &PsiNode<RsNode>| match element {
        AdjustedElement::Expr => PsiNode::<RsExpr>::from_psi_node(node.clone()).is_some(),
        AdjustedElement::StructLiteralField => {
            PsiNode::<RsStructLiteralField>::from_psi_node(node.clone()).is_some()
        }
    };
    let Some(node) = innermost_at(db, file, offset, accept)? else {
        return Ok(None);
    };
    let adjustments = match element {
        AdjustedElement::Expr => PsiNode::<RsExpr>::from_psi_node(node)
            .expect("invariant: checked above")
            .adjustments(db),
        AdjustedElement::StructLiteralField => PsiNode::<RsStructLiteralField>::from_psi_node(node)
            .expect("invariant: checked above")
            .adjustments(db),
    };
    Ok(Some(
        adjustments
            .iter()
            .map(|it| adjustment_info(db, it))
            .collect(),
    ))
}

fn adjustment_info(db: &RoverDb, adjustment: &Adjustment) -> AdjustmentInfo {
    let kind = match adjustment.kind {
        type_inference::AdjustmentKind::NeverToAny => AdjustmentKind::NeverToAny,
        type_inference::AdjustmentKind::Deref { overloaded } => match overloaded {
            None => AdjustmentKind::Deref,
            Some(Mutability::Immutable) => AdjustmentKind::OverloadedDeref,
            Some(Mutability::Mutable) => AdjustmentKind::OverloadedDerefMut,
        },
        type_inference::AdjustmentKind::BorrowReference { .. } => AdjustmentKind::BorrowReference,
        type_inference::AdjustmentKind::BorrowPointer { .. } => AdjustmentKind::BorrowPointer,
        type_inference::AdjustmentKind::ClosureFnPointer => AdjustmentKind::ClosureFnPointer,
        type_inference::AdjustmentKind::ReifyFnPointer => AdjustmentKind::ReifyFnPointer,
        type_inference::AdjustmentKind::UnsafeFnPointer => AdjustmentKind::UnsafeFnPointer,
        type_inference::AdjustmentKind::MutToConstPointer => AdjustmentKind::MutToConstPointer,
        type_inference::AdjustmentKind::Unsize => AdjustmentKind::Unsize,
    };
    AdjustmentInfo {
        kind,
        target: render(db, &adjustment.target),
    }
}

/// The error diagnostics of the inference results of all inference context owners of a file.
/// The top-level functions of a file with the timestamps of their inference results.
pub fn inference_timestamps(
    db: &RoverDb,
    file: FileId,
) -> HookResult<Vec<(String, std::time::Instant)>> {
    let rs_file = rs_file(db, file)?;
    let functions = rs_file
        .psi_node()
        .upcast()
        .children_of_type::<PsiNode<rover_syntax::generated::nodes::RsFunction>>(db);
    Ok(functions
        .into_iter()
        .filter_map(|function| {
            let name = rover_core::psi::ext::RsNamedElement::name(&function, db)
                .unwrap_or_default()
                .to_string();
            let owner = AnyRsInferenceContextOwner::from_psi_node(function.upcast())?;
            Some((name, owner.self_inference_result(db).timestamp()))
        })
        .collect())
}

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

/// `RsTypeResolvingTest.testType`: the type of the innermost type reference at `offset`, and,
/// for a path type resolving to a generic declaration, the type of its `pathPsiSubst`
/// rendering reparsed in its context.
pub fn type_reference_types_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
    normalize: bool,
    mode: TypeRenderMode,
) -> HookResult<Option<TypeReferenceTypes>> {
    let Some(type_at_caret) = innermost_at(db, file, offset, |it| {
        PsiNode::<RsTypeReference>::from_psi_node(it.clone()).is_some()
    })?
    else {
        return Ok(None);
    };
    let type_at_caret =
        PsiNode::<RsTypeReference>::from_psi_node(type_at_caret).expect("invariant: checked above");
    let ty = render_type_reference_type(db, &type_at_caret, normalize, mode);
    let reconstructed = reconstructed_type_reference(db, &type_at_caret)
        .map(|it| render_type_reference_type(db, &it, normalize, mode));
    Ok(Some(TypeReferenceTypes { ty, reconstructed }))
}

pub fn type_reference_needs_drop_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
) -> HookResult<Option<ThreeValuedLogic>> {
    let Some(type_ref) = innermost_at(db, file, offset, |it| {
        PsiNode::<RsTypeReference>::from_psi_node(it.clone()).is_some()
    })?
    else {
        return Ok(None);
    };
    let element = AnyRsElement::from_psi_node(type_ref.clone())
        .expect("invariant: a type reference is an RsElement");
    let type_ref =
        PsiNode::<RsTypeReference>::from_psi_node(type_ref).expect("invariant: checked above");
    let lookup = ImplLookup::relative_to(db, &element);
    Ok(Some(lookup.needs_drop(&type_ref.raw_type(db), &element)))
}

/// `RsTyTraitObjectRegionTest.doTest`: the region of the first trait object in the raw type
/// of the innermost type reference at `offset`.
pub fn type_reference_trait_object_region_at(
    db: &RoverDb,
    file: FileId,
    offset: TextSize,
) -> HookResult<Option<Option<String>>> {
    let Some(type_ref) = innermost_at(db, file, offset, |it| {
        PsiNode::<RsTypeReference>::from_psi_node(it.clone()).is_some()
    })?
    else {
        return Ok(None);
    };
    let type_ref =
        PsiNode::<RsTypeReference>::from_psi_node(type_ref).expect("invariant: checked above");
    let region = type_ref.raw_type(db).walk().find_map(|ty| match ty.kind() {
        TyKind::TraitObject(it) => Some(render_region(db, &it.region)),
        _ => None,
    });
    Ok(Some(region))
}

/// `Region.toString()`.
fn render_region(db: &RoverDb, region: &Region) -> String {
    match region {
        Region::ReEarlyBound(it) => it
            .parameter
            .name(db)
            .map_or_else(|| "<unknown>".to_owned(), |it| it.to_string()),
        Region::ReStatic => "'static".to_owned(),
        Region::ReUnknown => "'_".to_owned(),
    }
}

fn reconstructed_type_reference(
    db: &RoverDb,
    type_at_caret: &PsiNode<RsTypeReference>,
) -> Option<PsiNode<RsTypeReference>> {
    let path_type = type_at_caret.cast::<RsPathType>()?;
    if type_at_caret
        .raw_type(db)
        .contains_ty_of_class(|it| matches!(it.kind(), TyKind::Unknown))
    {
        return None;
    }
    let path = path_type.path(db)?;
    let resolved = path.reference(db)?.resolve(db)?;
    resolved.cast::<AnyRsGenericDeclaration>()?;
    let psi_subst = path_psi_subst(db, &path, &resolved, None);
    let options = PsiRenderingOptions {
        short_paths: false,
        ..PsiRenderingOptions::default()
    };
    let rendered = PsiSubstitutingPsiRenderer::new(options, vec![psi_subst])
        .render_type_reference(db, type_at_caret);
    let reconstructed = PsiNode::new(RsPsiFactory::new().create_type(&rendered));
    let context = AnyRsElement::from_psi_node(type_at_caret.upcast())
        .expect("invariant: a type reference is an RsElement");
    reconstructed.set_context(db, &context);
    Some(reconstructed)
}

fn render_type_reference_type(
    db: &RoverDb,
    type_reference: &PsiNode<RsTypeReference>,
    normalize: bool,
    mode: TypeRenderMode,
) -> String {
    let ty: Ty = if normalize {
        type_reference.norm_type(db)
    } else {
        type_reference.raw_type(db)
    };
    let no_qualified_names = FxHashSet::default();
    match mode {
        TypeRenderMode::WithLifetimes => ty.render_insertion_safe(
            db,
            None,
            usize::MAX,
            &no_qualified_names,
            true,
            true,
            true,
            false,
        ),
        TypeRenderMode::Default | TypeRenderMode::WithAliasNames => ty.render(
            db,
            None,
            usize::MAX,
            "<unknown>",
            "<anonymous>",
            "'<unknown>",
            "<unknown>",
            "{integer}",
            "{float}",
            &no_qualified_names,
            true,
            false,
            mode == TypeRenderMode::WithAliasNames,
            false,
        ),
    }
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
