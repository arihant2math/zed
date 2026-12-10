//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/types/infer/TyLowering.kt

use rover_base::stdext::recursion_guard;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{
    RsArrayType, RsFnPointerType, RsImplItem, RsLifetime, RsLifetimeParameter, RsMacroType,
    RsParenType, RsPath, RsPathType, RsRefLikeType, RsTraitItem, RsTraitType, RsTupleType,
    RsTypeAlias, RsTypeReference,
};
use rustc_hash::FxHashMap;

use crate::macros::MacroExpansionKind;
use crate::psi::element::{AnyRsElement, FromPsiNode, PsiElement, PsiNode, RsElement, RsNode};
use crate::psi::ext::{
    AnyRsGenericDeclaration, AnyRsGenericParameter, AnyRsTypeDeclarationElement, RsAbstractableExt,
    RsArrayTypeExt, RsFnPointerTypeExt, RsGenericDeclarationExt, RsPathExt, RsPolyboundExt,
    RsPossibleMacroCallExt, RsRefLikeTypeExt, RsReferenceElement, RsReferenceElementBase,
    RsTraitTypeExt, RsTypeDeclarationElement,
};
use crate::resolve::RsPathResolveResult;
use crate::resolve::known_items::KnownItemsRsElementExt;
use crate::resolve::ref_::{RsPathReferenceImpl, path_psi_subst};
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::{Const, ConstKind, CtConstParameter, CtInferVar};
use crate::types::extensions::ExtensionsRsTypeReferenceExt;
use crate::types::infer::fold::FoldExt;
use crate::types::regions::region::{ReEarlyBound, Region};
use crate::types::rs_psi_substitution::{AssocValue, TypeValue, Value};
use crate::types::substitution::{ConstSubstExt, FxIndexMap, Substitution, TypeSubstExt};
use crate::types::ty::{
    FnSig, Ty, TyAnon, TyArray, TyFunctionPointer, TyInteger, TyKind, TyPlaceholder, TyPointer,
    TyPrimitive, TyReference, TySlice, TyTraitObject, TyTuple, TyTypeParameter, TypeFoldable,
    TypeFolder, Unsafety,
};
use crate::utils::evaluation::{
    ConstExprEvaluatorRsElementExt, ConstExprEvaluatorRsExprExt, ConstExprEvaluatorTypeFoldableExt,
    PathExprResolver,
};

/// Guards against endless recursion through type parameter defaults, e.g. `struct S<T = S>`.
#[derive(PartialEq)]
struct DefaultValueKey(PsiNode<RsTypeReference>);

/// Lowers [`RsTypeReference`] to [`Ty`].
///
/// Prefer using `raw_type`/`norm_type` of `types::extensions`.
pub struct TyLowering<'db> {
    db: &'db RoverDb,
    resolved_nested_paths: FxHashMap<PsiNode<RsPath>, Vec<RsPathResolveResult<AnyRsElement>>>,
    declared_type_cache: FxHashMap<AnyRsTypeDeclarationElement, Ty>,
    generic_parameters_cache: FxHashMap<AnyRsGenericDeclaration, Vec<AnyRsGenericParameter>>,
}

impl<'db> TyLowering<'db> {
    fn new(
        db: &'db RoverDb,
        given_resolved_nested_paths: FxHashMap<
            PsiNode<RsPath>,
            Vec<RsPathResolveResult<AnyRsElement>>,
        >,
    ) -> TyLowering<'db> {
        TyLowering {
            db,
            resolved_nested_paths: given_resolved_nested_paths,
            declared_type_cache: FxHashMap::default(),
            generic_parameters_cache: FxHashMap::default(),
        }
    }

    // Keep in sync with TyFingerprint-create
    fn lower_ty(
        &mut self,
        type_: &PsiNode<RsTypeReference>,
        default_trait_object_region: Option<Region>,
    ) -> Ty {
        let db = self.db;
        macro_rules! cast {
            ($node:ty) => {
                match type_.cast::<$node>() {
                    Some(it) => it,
                    None => return Ty::unknown(),
                }
            };
        }

        match type_.kind() {
            SyntaxKind::PAREN_TYPE => {
                let type_ = cast!(RsParenType);
                match type_.type_reference(db) {
                    Some(inner) => self.lower_ty(&inner, default_trait_object_region),
                    None => Ty::unknown(),
                }
            }

            SyntaxKind::TUPLE_TYPE => {
                let type_ = cast!(RsTupleType);
                let types = type_
                    .type_reference_list(db)
                    .iter()
                    .map(|it| self.lower_ty(it, None))
                    .collect();
                Ty::from(TyTuple::new(types))
            }

            SyntaxKind::UNIT_TYPE => Ty::unit(),
            SyntaxKind::NEVER_TYPE => Ty::never(),
            SyntaxKind::INFER_TYPE => match type_.cast() {
                Some(origin) => Ty::from(TyPlaceholder { origin }),
                None => Ty::unknown(),
            },

            SyntaxKind::PATH_TYPE => {
                let type_ = cast!(RsPathType);
                let Some(path) = type_.path(db) else {
                    return Ty::unknown();
                };
                let raw_resolve_result = self.raw_multi_resolve_path(&path);

                if let Some(primitive_type) =
                    TyPrimitive::from_path(db, &path, true, Some(&raw_resolve_result))
                {
                    return primitive_type.to_ty();
                }

                let [single_resolve_result] = raw_resolve_result.as_slice() else {
                    return Ty::unknown();
                };
                let target = &single_resolve_result.element;
                let target_kind = target.kind();
                let bound_element = self.instantiate_path_generics(
                    &path,
                    target.clone(),
                    &single_resolve_result.resolved_subst,
                    &PathExprResolver::default(),
                    target_kind == SyntaxKind::TRAIT_ITEM,
                );

                if path.has_cself(db) {
                    if let Some(impl_) = target.cast::<PsiNode<RsImplItem>>() {
                        let Some(type_reference) = impl_.type_reference(db) else {
                            // `impl {}`
                            return Ty::unknown();
                        };
                        if path.contexts(db).any(|it| it == type_reference.upcast()) {
                            // `impl Self {}`
                            return Ty::unknown();
                        }
                        let key = AnyRsTypeDeclarationElement::from(impl_);
                        if let Some(ty) = self.declared_type_cache.get(&key) {
                            return ty.clone();
                        }
                        let ty = self.lower_ty(&type_reference, None);
                        self.declared_type_cache.insert(key, ty.clone());
                        return ty;
                    }
                    if let Some(trait_) = target.cast::<PsiNode<RsTraitItem>>() {
                        let key = AnyRsTypeDeclarationElement::from(trait_.clone());
                        return self
                            .declared_type_cache
                            .entry(key)
                            .or_insert_with(|| {
                                Ty::from(TyTypeParameter::self_with_item(trait_.into()))
                            })
                            .clone();
                    }
                }

                if target_kind == SyntaxKind::TRAIT_ITEM {
                    let traits = bound_element
                        .downcast::<PsiNode<RsTraitItem>>()
                        .into_iter()
                        .collect();
                    return Ty::from(TyTraitObject::new(
                        traits,
                        default_trait_object_region.unwrap_or(Region::ReUnknown),
                        false,
                    ));
                }

                let Some(declaration) = target.cast::<AnyRsTypeDeclarationElement>() else {
                    return Ty::unknown();
                };
                let declared_type = match self.declared_type_cache.get(&declaration) {
                    Some(ty) => ty.clone(),
                    None => {
                        let ty = declaration.declared_type(db);
                        self.declared_type_cache.insert(declaration, ty.clone());
                        ty
                    }
                };
                let ty = substitute_with_trait_object_region(
                    db,
                    &declared_type,
                    &bound_element.subst,
                    default_trait_object_region.unwrap_or(Region::ReStatic),
                );
                // Ignore associated type aliases, as these are usually not very useful
                match target.cast::<PsiNode<RsTypeAlias>>() {
                    Some(alias) if !alias.owner(db).is_impl_or_trait() => {
                        match bound_element.downcast::<PsiNode<RsTypeAlias>>() {
                            Some(alias) => ty.with_alias(alias),
                            None => ty,
                        }
                    }
                    _ => ty,
                }
            }

            SyntaxKind::REF_LIKE_TYPE => {
                let type_ = cast!(RsRefLikeType);
                let base = type_.type_reference(db);
                if type_.is_ref(db) {
                    let ref_region = type_.lifetime(db).resolve(db);
                    let base_ty = match base {
                        Some(base) => self.lower_ty(&base, Some(ref_region.clone())),
                        None => Ty::unknown(),
                    };
                    Ty::from(TyReference {
                        region: ref_region,
                        ..TyReference::new(base_ty, type_.mutability(db))
                    })
                } else if type_.is_pointer(db) {
                    let base_ty = match base {
                        Some(base) => self.lower_ty(&base, Some(Region::ReStatic)),
                        None => Ty::unknown(),
                    };
                    Ty::from(TyPointer::new(base_ty, type_.mutability(db)))
                } else {
                    Ty::unknown()
                }
            }

            SyntaxKind::ARRAY_TYPE => {
                let type_ = cast!(RsArrayType);
                let component_type = match type_.type_reference(db) {
                    Some(it) => self.lower_ty(&it, None),
                    None => Ty::unknown(),
                };
                if type_.is_slice(db) {
                    Ty::from(TySlice::new(component_type))
                } else {
                    let const_ = match type_.expr(db) {
                        Some(expr) if is_inferred_const_arg(&expr.upcast()) => {
                            Const::from(CtInferVar::new(None))
                        }
                        Some(expr) => expr.evaluate(
                            db,
                            &Ty::integer(TyInteger::USize),
                            Some(&PathExprResolver::default()),
                        ),
                        None => Const::unknown(),
                    };
                    Ty::from(TyArray::new(component_type, const_))
                }
            }

            SyntaxKind::FN_POINTER_TYPE => {
                let type_ = cast!(RsFnPointerType);
                let param_types = type_
                    .value_parameters(db)
                    .iter()
                    .map(|p| match p.type_reference(db) {
                        Some(it) => self.lower_ty(&it, None),
                        None => Ty::unknown(),
                    })
                    .collect();
                let ret_type = match type_.ret_type(db) {
                    Some(ret_type) => match ret_type.type_reference(db) {
                        Some(it) => self.lower_ty(&it, None),
                        None => Ty::unknown(),
                    },
                    None => Ty::unit(),
                };
                Ty::from(TyFunctionPointer::new(FnSig::new(
                    param_types,
                    ret_type,
                    Unsafety::from_boolean(type_.is_unsafe(db)),
                )))
            }

            SyntaxKind::TRAIT_TYPE => {
                let type_ = cast!(RsTraitType);
                let mut has_sized_unbound = false;
                let mut has_unresolved_bound = false;
                let polybounds = type_.polybound_list(db);
                let mut trait_bounds = Vec::new();
                for polybound in &polybounds {
                    if polybound.has_q(db) {
                        has_sized_unbound = true;
                        continue;
                    }
                    let Some(path) = polybound
                        .bound(db)
                        .and_then(|it| it.trait_ref(db))
                        .and_then(|it| it.path(db))
                    else {
                        continue;
                    };
                    let mut resolved = self.raw_multi_resolve_path(&path);
                    let (Some(res), true) = (resolved.pop(), resolved.is_empty()) else {
                        has_unresolved_bound = true;
                        continue;
                    };
                    let bound = self.instantiate_path_generics(
                        &path,
                        res.element,
                        &res.resolved_subst,
                        &PathExprResolver::default(),
                        true,
                    );
                    if let Some(bound) = bound.downcast::<PsiNode<RsTraitItem>>() {
                        trait_bounds.push(bound);
                    }
                }
                if type_.is_impl(db) {
                    if !has_sized_unbound {
                        if let Some(sized) = type_.known_items(db).sized(db) {
                            trait_bounds.push(BoundElement::new(sized));
                        }
                    }
                    return Ty::from(TyAnon::new(db, Some(type_), trait_bounds));
                }
                if trait_bounds.is_empty() {
                    return Ty::unknown();
                }
                let region_bound = polybounds
                    .iter()
                    .find_map(|it| it.bound(db).and_then(|it| it.lifetime(db)))
                    .map(|it| it.resolve(db))
                    .or(default_trait_object_region)
                    .unwrap_or(Region::ReStatic);
                Ty::from(TyTraitObject::new(
                    trait_bounds,
                    region_bound,
                    has_unresolved_bound,
                ))
            }

            SyntaxKind::MACRO_TYPE => {
                let type_ = cast!(RsMacroType);
                let expansion = type_.macro_call(db).and_then(|it| it.expansion(db));
                match expansion.map(|it| it.kind) {
                    Some(MacroExpansionKind::Type { type_ }) => self.lower_ty(&type_, None),
                    _ => Ty::unknown(),
                }
            }

            _ => Ty::unknown(),
        }
    }

    fn raw_multi_resolve_path(
        &mut self,
        path: &PsiNode<RsPath>,
    ) -> Vec<RsPathResolveResult<AnyRsElement>> {
        if !self.resolved_nested_paths.contains_key(path) {
            self.resolved_nested_paths
                .extend(RsPathReferenceImpl::resolve_neighbor_paths(self.db, path));
        }
        self.resolved_nested_paths
            .get(path)
            .cloned()
            .unwrap_or_default()
    }

    fn instantiate_path_generics<T: RsElement + Clone>(
        &mut self,
        path: &PsiNode<RsPath>,
        element: T,
        subst: &Substitution,
        resolver: &PathExprResolver,
        with_assoc: bool,
    ) -> BoundElement<T> {
        let db = self.db;
        let Some(declaration) = AnyRsGenericDeclaration::from_psi_node(element.psi()) else {
            return BoundElement::with_subst(element, subst.clone());
        };

        let generic_parameters: Vec<AnyRsElement> = self
            .generic_parameters_cache
            .entry(declaration.clone())
            .or_insert_with(|| declaration.get_generic_parameters(db, true, true, true))
            .iter()
            .filter_map(|it| AnyRsElement::from_psi_node(it.psi()))
            .collect();
        let Some(resolved) = AnyRsElement::from_psi_node(element.psi()) else {
            return BoundElement::with_subst(element, subst.clone());
        };
        let psi_substitution = path_psi_subst(db, path, &resolved, Some(&generic_parameters));

        let mut type_subst = FxIndexMap::default();
        for (param, value) in &psi_substitution.type_subst {
            let param_ty = TyTypeParameter::named(db, param);
            let value_ty = match value {
                Value::DefaultValue(default) => {
                    let default_value = &default.value;
                    let default_value_ty =
                        recursion_guard(DefaultValueKey(default_value.clone()), || {
                            default_value.raw_type(db)
                        })
                        .unwrap_or_else(Ty::unknown);
                    let default_value_ty = match &default.self_ty {
                        Some(self_ty) => default_value_ty.substitute(
                            &[(TyTypeParameter::self_(), self_ty.clone())]
                                .into_iter()
                                .collect::<FxIndexMap<_, _>>()
                                .to_type_subst(),
                        ),
                        None => default_value_ty,
                    };
                    default_value_ty.substitute(&type_subst.clone().to_type_subst())
                }
                Value::OptionalAbsent => Ty::from(param_ty.clone()),
                Value::Present(TypeValue::InAngles(value)) => self.lower_ty(value, None),
                Value::Present(TypeValue::FnSugar(input_args)) => {
                    if input_args.is_empty() {
                        Ty::unit()
                    } else {
                        let types = input_args
                            .iter()
                            .map(|it| match it {
                                Some(it) => self.lower_ty(it, None),
                                None => Ty::unknown(),
                            })
                            .collect();
                        Ty::from(TyTuple::new(types))
                    }
                }
                Value::RequiredAbsent => Ty::unknown(),
            };
            type_subst.insert(param_ty, value_ty);
        }

        let mut region_subst = FxIndexMap::default();
        for (psi_param, psi_value) in &psi_substitution.region_subst {
            if let Value::Present(value) = psi_value {
                region_subst.insert(ReEarlyBound::new(db, psi_param), value.resolve(db));
            }
        }

        let mut const_subst = FxIndexMap::default();
        for (psi_param, psi_value) in &psi_substitution.const_subst {
            let param = CtConstParameter::new(db, psi_param);
            let expected_ty = || {
                psi_param
                    .type_reference(db)
                    .map_or_else(Ty::unknown, |it| it.norm_type(db))
            };
            let value = match psi_value {
                Value::OptionalAbsent => Const::from(param.clone()),
                Value::RequiredAbsent => Const::unknown(),
                Value::Present(value) if is_inferred_const_arg(&value.psi()) => {
                    Const::from(CtInferVar::new(None))
                }
                Value::Present(value) => value.to_const(db, &expected_ty(), Some(resolver)),
                Value::DefaultValue(value) => value
                    .to_const(db, &expected_ty(), Some(resolver))
                    .substitute(&const_subst.clone().to_const_subst()),
            };
            const_subst.insert(param, value);
        }

        let new_subst = Substitution::new(type_subst, region_subst, const_subst);

        let mut assoc = FxIndexMap::default();
        if with_assoc {
            for (key, value) in &psi_substitution.assoc {
                let ty = match value {
                    AssocValue::Present(value) => self.lower_ty(value, None),
                    AssocValue::FnSugarImplicitRet => Ty::unit(),
                };
                assoc.insert(key.clone(), ty);
            }
        }

        BoundElement::with_subst_and_assoc(element, subst + &new_subst, assoc)
    }

    pub fn lower_type_reference(db: &RoverDb, type_: &PsiNode<RsTypeReference>) -> Ty {
        TyLowering::new(db, FxHashMap::default())
            .lower_ty(type_, None)
            .fold_ty_placeholder_with_ty_infer()
    }

    pub fn lower_path_generics<T: RsElement + Clone>(
        db: &RoverDb,
        path: &PsiNode<RsPath>,
        element: T,
        subst: &Substitution,
        resolver: &PathExprResolver,
        resolved_nested_paths: FxHashMap<PsiNode<RsPath>, Vec<RsPathResolveResult<AnyRsElement>>>,
    ) -> BoundElement<T> {
        TyLowering::new(db, resolved_nested_paths)
            .instantiate_path_generics(path, element, subst, resolver, true)
            .fold_ty_placeholder_with_ty_infer()
    }
}

/// `_` as an array length or a const generic argument, inferred like a `_` type.
fn is_inferred_const_arg(arg: &PsiNode<RsNode>) -> bool {
    matches!(
        arg.kind(),
        SyntaxKind::UNDERSCORE_EXPR | SyntaxKind::INFER_TYPE
    )
}

pub trait TyLoweringExt {
    /// The region a lifetime refers to: `'static`, a lifetime parameter, or unknown.
    fn resolve(&self, db: &RoverDb) -> Region;
}

impl TyLoweringExt for PsiNode<RsLifetime> {
    fn resolve(&self, db: &RoverDb) -> Region {
        if self.reference_name(db).as_deref() == Some("'static") {
            return Region::ReStatic;
        }
        let resolved = self
            .reference(db)
            .and_then(|reference| reference.resolve(db));
        match resolved.and_then(|it| it.cast::<PsiNode<RsLifetimeParameter>>()) {
            Some(parameter) => Region::ReEarlyBound(ReEarlyBound::new(db, &parameter)),
            None => Region::ReUnknown,
        }
    }
}

impl TyLoweringExt for Option<PsiNode<RsLifetime>> {
    fn resolve(&self, db: &RoverDb) -> Region {
        match self {
            Some(lifetime) => lifetime.resolve(db),
            None => Region::ReUnknown,
        }
    }
}

struct TraitObjectRegionSubstituter<'a> {
    db: &'a RoverDb,
    subst: &'a Substitution,
    default_trait_object_region: Region,
}

impl TraitObjectRegionSubstituter<'_> {
    fn handle_trait_object(&self, param_ty: &TyTypeParameter) -> Option<Ty> {
        let ty = self.subst.get_ty_type_parameter(param_ty)?.clone();
        let TyKind::TraitObject(trait_object) = ty.kind() else {
            return Some(ty);
        };
        if !trait_object.region.is_unknown() {
            return Some(ty);
        }
        let bounds = param_ty.region_bounds(self.db);
        let region = match bounds.as_slice() {
            [] => self.default_trait_object_region.clone(),
            [bound] => bound.substitute(self.subst),
            _ => Region::ReUnknown,
        };
        Some(Ty::from(TyTraitObject::new(
            trait_object.traits.clone(),
            region,
            trait_object.has_unresolved_bound,
        )))
    }
}

impl TypeFolder for TraitObjectRegionSubstituter<'_> {
    fn fold_ty(&mut self, ty: Ty) -> Ty {
        match ty.kind() {
            TyKind::TypeParameter(param_ty) => self.handle_trait_object(param_ty).unwrap_or(ty),
            _ if ty.needs_subst() => ty.super_fold_with(self),
            _ => ty,
        }
    }

    fn fold_region(&mut self, region: Region) -> Region {
        match &region {
            Region::ReEarlyBound(it) => self.subst.get_re_early_bound(it).cloned(),
            _ => None,
        }
        .unwrap_or(region)
    }

    fn fold_const(&mut self, const_: Const) -> Const {
        match const_.kind() {
            ConstKind::ConstParameter(it) => self.subst.get_ct_const_parameter(it).cloned(),
            _ if const_.has_ct_const_parameters() => Some(const_.super_fold_with(self)),
            _ => None,
        }
        .unwrap_or(const_)
    }
}

fn substitute_with_trait_object_region<T: TypeFoldable>(
    db: &RoverDb,
    value: &T,
    subst: &Substitution,
    default_trait_object_region: Region,
) -> T {
    value
        .fold_with(&mut TraitObjectRegionSubstituter {
            db,
            subst,
            default_trait_object_region,
        })
        .try_evaluate()
}
