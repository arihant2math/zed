//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/PatternMatching.kt

use rover_base::openapiext::testmark::Testmark;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsPat, RsPatBinding, RsPatStruct, RsPath};
use rustc_hash::FxHashMap;
use smol_str::SmolStr;

use crate::psi::element::{AnyRsElement, FromPsiNode, PsiNode};
use crate::psi::ext::{
    AnyRsFieldsOwner, AnyRsGenericDeclaration, RsBindingModeKind, RsDocAndAttributeOwnerExt,
    RsEnumVariantExt, RsFieldsOwnerExt, RsLitExprExt, RsNamedElement, RsPatBindingExt,
    RsPatFieldExt, RsPatFieldKind, RsReferenceElement, RsTypeDeclarationElement,
};
use crate::stubs::stub_implementations::RsStubLiteralKind;
use crate::types::consts::const_::{Const, ConstExpr, ConstExprValue};
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::infer::fold::FoldExt;
use crate::types::infer::type_inference_walker::RsTypeInferenceWalker;
use crate::types::substitution::Substitution;
use crate::types::ty::{
    AnyRsStructOrEnumItemElement, Mutability, Ty, TyArray, TyInfer, TyInteger, TyKind, TyReference,
    TySlice,
};

pub trait PatternMatchingExt {
    /// Infers the types of the bindings of the pattern matched against a value of type `type_`
    /// and writes them to the inference context. `def_bm` is the default binding mode, which is
    /// `BindByValue(Mutability::Immutable)` at the top level.
    fn extract_bindings(
        &self,
        fcx: &mut RsTypeInferenceWalker<'_, '_>,
        type_: Ty,
        def_bm: RsBindingModeKind,
    );
}

impl PatternMatchingExt for PsiNode<RsPat> {
    fn extract_bindings(
        &self,
        fcx: &mut RsTypeInferenceWalker<'_, '_>,
        type_: Ty,
        def_bm: RsBindingModeKind,
    ) {
        let ctx = fcx.ctx;
        let lookup = fcx.lookup;
        let db = ctx.db;
        match self.syntax_node(db) {
            RsPat::PatWild(_) => fcx.write_pat_ty(self, type_),
            RsPat::PatConst(pat) => {
                let Some(expr) = pat.expr() else {
                    fcx.write_pat_ty(self, strip_references(&type_, def_bm).0);
                    return;
                };
                if let RsExpr::PathExpr(path_expr) = &expr {
                    let expr = PsiNode::new(expr.clone());
                    let inferred = fcx.infer_type(&expr);
                    let resolved = fcx.get_resolved_path(&PsiNode::new(path_expr.clone()));
                    let is_constant = matches!(
                        resolved.as_slice(),
                        [path] if matches!(path.element(), AnyRsElement::Constant(_))
                    );
                    let expected = if is_constant {
                        type_
                    } else {
                        strip_references(&type_, def_bm).0
                    };
                    if let Some(element) = AnyRsElement::from_psi_node(expr.upcast()) {
                        fcx.coerce(&element, inferred, expected.clone());
                    }
                    fcx.write_pat_ty(self, expected);
                } else {
                    let is_string = matches!(
                        &expr,
                        RsExpr::LitExpr(lit)
                            if matches!(
                                PsiNode::new(lit.clone()).stub_kind(db),
                                Some(RsStubLiteralKind::String { .. })
                            )
                    );
                    let expected = if is_string {
                        type_
                    } else {
                        strip_references(&type_, def_bm).0
                    };
                    fcx.write_pat_ty(self, expected.clone());
                    fcx.infer_type_coercable_to(&PsiNode::new(expr), expected);
                }
            }
            RsPat::PatRef(pat) => {
                let referenced = match type_.kind() {
                    TyKind::Reference(reference) => reference.referenced.clone(),
                    _ => Ty::unknown(),
                };
                if let Some(inner) = pat.pat() {
                    PsiNode::new(inner).extract_bindings(
                        fcx,
                        referenced,
                        RsBindingModeKind::BindByValue(Mutability::Immutable),
                    );
                }
                fcx.write_pat_ty(self, type_);
            }
            RsPat::PatRange(pat) => {
                let (expected, _) = strip_references(&type_, def_bm);
                fcx.write_pat_ty(self, expected.clone());
                for pat_const in pat.pat_const_list() {
                    if let Some(expr) = pat_const.expr() {
                        fcx.infer_type_coercable_to(&PsiNode::new(expr), expected.clone());
                    }
                }
            }
            RsPat::PatIdent(pat) => {
                let binding_type = match pat.pat_binding() {
                    Some(binding) => {
                        let binding = PsiNode::new(binding);
                        let resolved = binding
                            .reference(db)
                            .and_then(|reference| reference.resolve(db));
                        if matches!(resolved, Some(AnyRsElement::EnumVariant(_))) {
                            strip_references(&type_, def_bm).0
                        } else {
                            binding_infer_type(db, &binding, type_.clone(), def_bm)
                        }
                    }
                    None => type_.clone(),
                };
                fcx.write_pat_ty(self, binding_type);
                if let Some(inner) = pat.pat() {
                    PsiNode::new(inner).extract_bindings(
                        fcx,
                        type_,
                        RsBindingModeKind::BindByValue(Mutability::Immutable),
                    );
                }
            }
            RsPat::PatTup(pat) => {
                let (expected, bm) = strip_references(&type_, def_bm);
                fcx.write_pat_ty(self, expected.clone());
                let types = match expected.kind() {
                    TyKind::Tuple(tuple) => tuple.types.as_slice(),
                    _ => &[],
                };
                let pat_list = pat_list(pat.pat_list());
                infer_tuple_fields_types(fcx, &pat_list, bm, types.len(), |index| {
                    types.get(index).cloned().unwrap_or_else(Ty::unknown)
                });
            }
            RsPat::PatTupleStruct(pat) => {
                let (expected, bm) = strip_references(&type_, def_bm);
                let path = pat.path().map(PsiNode::new);
                let Some(item) = resolve_fields_owner(db, path.as_ref(), &expected) else {
                    fcx.write_pat_ty(self, expected);
                    return;
                };
                let expected = instantiate_unknown_adt(fcx, &item, expected);
                fcx.write_pat_ty(self, expected.clone());
                let tuple_fields = item.positional_fields(db);
                let subst = expected.type_parameter_values(db);
                let pat_list = pat_list(pat.pat_list());
                infer_tuple_fields_types(fcx, &pat_list, bm, tuple_fields.len(), |index| {
                    tuple_fields
                        .get(index)
                        .and_then(|field| field.type_reference(db))
                        .map(|type_reference| {
                            type_reference
                                .raw_type(db)
                                .substitute_and_normalize_or_unknown(&subst, ctx, lookup, 0)
                        })
                        .unwrap_or_else(Ty::unknown)
                });
            }
            RsPat::PatStruct(pat) => {
                let (expected, mut_) = strip_references(&type_, def_bm);
                let pat = PsiNode::new(pat);
                let path = pat.syntax_node(db).path().map(PsiNode::new);
                let item = resolve_fields_owner(db, path.as_ref(), &expected);
                let expected = match &item {
                    Some(item) => instantiate_unknown_adt(fcx, item, expected),
                    None => expected,
                };
                fcx.write_pat_ty(self, expected.clone());
                if let Some(item) = item {
                    extract_struct_pat_bindings(fcx, &pat, &item, &expected, mut_);
                }
            }
            RsPat::PatSlice(pat) => {
                let (expected, bm) = strip_references(&type_, def_bm);
                fcx.write_pat_ty(self, expected.clone());
                infer_slice_pats_types(fcx, &pat_list(pat.pat_list()), bm, &expected);
            }
            RsPat::PatBox(pat) => {
                let (expected, bm) = strip_references(&type_, def_bm);
                fcx.write_pat_ty(self, expected.clone());
                if let TyKind::Adt(adt) = expected.kind()
                    && expected.is_box(db)
                {
                    let Some(boxed) = adt.type_arguments.first() else {
                        return;
                    };
                    if let Some(inner) = pat.pat() {
                        PsiNode::new(inner).extract_bindings(fcx, boxed.clone(), bm);
                    }
                }
            }
            RsPat::OrPat(pat) => {
                for inner in pat_list(pat.pat_list()) {
                    inner.extract_bindings(fcx, type_.clone(), def_bm);
                }
                fcx.write_pat_ty(self, type_);
            }
            RsPat::PatRest(_) | RsPat::PatMacro(_) => {}
        }
    }
}

fn pat_list(pats: impl Iterator<Item = RsPat>) -> Vec<PsiNode<RsPat>> {
    pats.map(PsiNode::new).collect()
}

/// The struct or enum variant whose fields the pattern with the path `path` matches.
fn resolve_fields_owner(
    db: &RoverDb,
    path: Option<&PsiNode<RsPath>>,
    expected: &Ty,
) -> Option<AnyRsFieldsOwner> {
    let resolved = path
        .and_then(|path| path.reference(db))
        .and_then(|reference| reference.resolve(db))
        .and_then(|element| element.cast::<AnyRsFieldsOwner>());
    resolved.or_else(|| match expected.kind() {
        TyKind::Adt(adt) => match &adt.item {
            AnyRsStructOrEnumItemElement::StructItem(item) => {
                Some(AnyRsFieldsOwner::StructItem(item.clone()))
            }
            AnyRsStructOrEnumItemElement::EnumItem(_) => None,
        },
        _ => None,
    })
}

/// The type of a struct or enum variant pattern matched against a value whose type is not known
/// yet, like a diverging scrutinee in `if let Some(x) = return`: the ADT of `item` with fresh type
/// variables, unified with `expected`.
fn instantiate_unknown_adt(
    fcx: &RsTypeInferenceWalker<'_, '_>,
    item: &AnyRsFieldsOwner,
    expected: Ty,
) -> Ty {
    if !matches!(expected.kind(), TyKind::Infer(TyInfer::TyVar(_))) {
        return expected;
    }
    let db = fcx.ctx.db;
    let (declaration, declared_ty) = match item {
        AnyRsFieldsOwner::StructItem(item) => (
            AnyRsGenericDeclaration::from(item.clone()),
            item.declared_type(db),
        ),
        AnyRsFieldsOwner::EnumVariant(variant) => {
            let item = variant.parent_enum(db);
            (
                AnyRsGenericDeclaration::from(item.clone()),
                item.declared_type(db),
            )
        }
    };
    let subst = fcx.ctx.instantiate_bounds_rs_generic_declaration(
        fcx.lookup,
        &declaration,
        None,
        &Substitution::empty(),
    );
    let ty = declared_ty.substitute(&subst);
    if fcx.ctx.combine_types(&expected, &ty).is_err() {
        return expected;
    }
    ty
}

fn extract_struct_pat_bindings(
    fcx: &mut RsTypeInferenceWalker<'_, '_>,
    pat: &PsiNode<RsPatStruct>,
    item: &AnyRsFieldsOwner,
    expected: &Ty,
    mut_: RsBindingModeKind,
) {
    let ctx = fcx.ctx;
    let lookup = fcx.lookup;
    let db = ctx.db;
    let ast = pat.syntax_node(db);

    let mut struct_fields = FxHashMap::default();
    for field in item.named_fields(db) {
        if let Some(name) = field.name(db) {
            struct_fields.insert(name, field.type_reference(db));
        }
    }
    for (index, field) in item.positional_fields(db).iter().enumerate() {
        struct_fields.insert(SmolStr::new(index.to_string()), field.type_reference(db));
    }
    let subst = expected.type_parameter_values(db);

    for pat_field in ast.pat_field_list() {
        let pat_field = PsiNode::new(pat_field);
        if !pat_field.exists_after_expansion_self(db) {
            continue;
        }
        let kind = pat_field.pat_field_kind(db);
        let field_type = struct_fields
            .get(&kind.field_name(db))
            .cloned()
            .flatten()
            .map(|type_reference| {
                type_reference
                    .raw_type(db)
                    .substitute_and_normalize_or_unknown(&subst, ctx, lookup, 0)
            })
            .unwrap_or_else(Ty::unknown);

        match kind {
            RsPatFieldKind::Full { pat, .. } => {
                pat.extract_bindings(fcx, field_type.clone(), mut_);
                fcx.write_pat_field_ty(&pat_field, field_type);
            }
            RsPatFieldKind::Shorthand { binding, is_box } => {
                let binding_type = match field_type.kind() {
                    TyKind::Adt(adt) if is_box => match adt.type_arguments.first() {
                        Some(argument) => argument.clone(),
                        None => return,
                    },
                    _ => field_type,
                };
                let binding_type = binding_infer_type(db, &binding, binding_type, mut_);
                fcx.write_pat_field_ty(&pat_field, binding_type);
            }
        }
    }
}

fn is_rest(db: &RoverDb, pat: &PsiNode<RsPat>) -> bool {
    match pat.syntax_node(db) {
        RsPat::PatRest(_) => true,
        RsPat::PatIdent(ident) => matches!(ident.pat(), Some(RsPat::PatRest(_))),
        _ => false,
    }
}

fn infer_slice_pats_types(
    fcx: &mut RsTypeInferenceWalker<'_, '_>,
    pat_list: &[PsiNode<RsPat>],
    bm: RsBindingModeKind,
    slice_type: &Ty,
) {
    let db = fcx.ctx.db;
    let (element_type, rest_type) = match slice_type.kind() {
        TyKind::Array(array) => (
            array.base.clone(),
            Ty::from(TyArray {
                const_: calc_rest_size(db, pat_list, array),
                ..array.clone()
            }),
        ),
        TyKind::Slice(TySlice { element_type, .. }) => (element_type.clone(), slice_type.clone()),
        _ => (Ty::unknown(), Ty::unknown()),
    };

    for pat in pat_list {
        let pat_type = if is_rest(db, pat) {
            rest_type.clone()
        } else {
            element_type.clone()
        };
        pat.extract_bindings(fcx, pat_type, bm);
    }
}

/// The size of the array matched by the rest pattern of `pat_list`.
fn calc_rest_size(db: &RoverDb, pat_list: &[PsiNode<RsPat>], array_ty: &TyArray) -> Const {
    let Some(array_size) = array_ty.size() else {
        return Const::unknown();
    };

    let pat_rest_count = pat_list.iter().filter(|pat| is_rest(db, pat)).count();
    if pat_rest_count != 1 {
        PatternMatchingTestMarks::MULTIPLE_REST_PATS.hit();
        return Const::unknown();
    }

    let rest_size = array_size - pat_list.len() as i64 + 1;
    if rest_size < 0 {
        PatternMatchingTestMarks::NEGATIVE_REST_SIZE.hit();
        return Const::unknown();
    }

    ConstExpr::Value(ConstExprValue::Integer {
        value: rest_size,
        expected_ty: Ty::integer(TyInteger::USize),
    })
    .to_const()
}

fn infer_tuple_fields_types(
    fcx: &mut RsTypeInferenceWalker<'_, '_>,
    pat_list: &[PsiNode<RsPat>],
    bm: RsBindingModeKind,
    tuple_size: usize,
    type_: impl Fn(usize) -> Ty,
) {
    let db = fcx.ctx.db;
    // In correct code, tuple or tuple struct patterns contain only one `..` pattern.
    // But it's pretty simple to support type inference for cases with multiple `..` patterns
    // like `let (x, .., y, .., z) = tuple` just ignoring all binding between first and last `..`
    // patterns.
    let mut first_pat_rest_index = usize::MAX;
    let mut last_pat_rest_index = None;
    for (index, pat) in pat_list.iter().enumerate() {
        if is_rest(db, pat) {
            first_pat_rest_index = first_pat_rest_index.min(index);
            last_pat_rest_index = Some(index);
        }
    }

    for (index, pat) in pat_list.iter().enumerate() {
        let field_type = if index < first_pat_rest_index {
            type_(index)
        } else if last_pat_rest_index.is_none_or(|last| index > last) {
            match tuple_size.checked_sub(pat_list.len() - index) {
                Some(field_index) => type_(field_index),
                None => Ty::unknown(),
            }
        } else {
            Ty::unknown()
        };
        pat.extract_bindings(fcx, field_type, bm);
    }
}

fn binding_infer_type(
    db: &RoverDb,
    binding: &PsiNode<RsPatBinding>,
    expected: Ty,
    def_bm: RsBindingModeKind,
) -> Ty {
    let bm = match binding.binding_kind(db) {
        RsBindingModeKind::BindByValue(Mutability::Immutable) => def_bm,
        bm => bm,
    };
    match bm {
        RsBindingModeKind::BindByReference(mutability) => {
            Ty::from(TyReference::new(expected, mutability))
        }
        RsBindingModeKind::BindByValue(_) => expected,
    }
}

fn strip_references(ty: &Ty, def_bm: RsBindingModeKind) -> (Ty, RsBindingModeKind) {
    let mut bm = def_bm;
    let mut ty = ty;
    while let TyKind::Reference(reference) = ty.kind() {
        bm = match bm {
            RsBindingModeKind::BindByValue(_) => {
                RsBindingModeKind::BindByReference(reference.mutability)
            }
            RsBindingModeKind::BindByReference(Mutability::Immutable) => {
                RsBindingModeKind::BindByReference(Mutability::Immutable)
            }
            RsBindingModeKind::BindByReference(Mutability::Mutable) => {
                RsBindingModeKind::BindByReference(reference.mutability)
            }
        };
        ty = &reference.referenced;
    }
    (ty.clone(), bm)
}

#[derive(Debug, Clone, Copy)]
pub struct PatternMatchingTestMarks;

impl PatternMatchingTestMarks {
    pub const MULTIPLE_REST_PATS: Testmark =
        Testmark::new("PatternMatchingTestMarks.MultipleRestPats");
    pub const NEGATIVE_REST_SIZE: Testmark =
        Testmark::new("PatternMatchingTestMarks.NegativeRestSize");
}
