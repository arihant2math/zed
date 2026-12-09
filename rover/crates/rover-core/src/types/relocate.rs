//! [`Relocate`] for types and the data of inference results, so that the inference results of
//! functions outlive edits of other functions of their file.

use std::sync::Arc;

use rover_db::relocate::{Relocate, TreeRelocation};

use crate::resolve::impl_lookup::TraitImplSource;
use crate::resolve::ref_::MethodResolveVariant;
use crate::types::bound_element::BoundElement;
use crate::types::consts::const_::{
    BinaryOperator, Const, ConstExpr, ConstExprValue, ConstKind, CtConstParameter, CtInferVar,
    CtUnevaluated, CtValue, FreshCtInferVar, UnaryOperator,
};
use crate::types::infer::type_inference::{
    Adjustment, AdjustmentKind, ExpectedType, InferredMethodCallInfo, ResolvedPath,
    ResolvedPathKind, TypeError,
};
use crate::types::regions::region::{ReEarlyBound, Region};
use crate::types::substitution::Substitution;
use crate::types::ty::{
    AnyRsStructOrEnumItemElement, AutoBorrowMutability, FloatVar, FnSig, FreshTyInfer, IntVar,
    Mutability, RsCallable, Ty, TyAdt, TyAnon, TyArray, TyClosure, TyFloat, TyFunctionDef,
    TyFunctionPointer, TyInfer, TyInteger, TyKind, TyPlaceholder, TyPointer, TyProjection,
    TyReference, TySlice, TyTraitObject, TyTuple, TyTypeParameter, TyVar, TypeParameter, Unsafety,
};
use crate::utils::rs_diagnostic::{
    FixDescriptor, RsDiagnostic, RsDiagnosticKind, TypeError as TypeErrorDiagnostic,
};

macro_rules! relocate_unchanged {
    ($($ty:ty),* $(,)?) => {
        $(
            impl Relocate for $ty {
                fn relocate(&self, _: &TreeRelocation) -> Option<$ty> {
                    Some(self.clone())
                }
            }
        )*
    };
}

macro_rules! relocate_struct {
    ($ty:ident { $($field:ident),* $(,)? }) => {
        impl Relocate for $ty {
            fn relocate(&self, relocation: &TreeRelocation) -> Option<$ty> {
                Some($ty {
                    $($field: self.$field.relocate(relocation)?,)*
                })
            }
        }
    };
}

relocate_unchanged!(
    Mutability,
    AutoBorrowMutability,
    Unsafety,
    TyInteger,
    TyFloat,
    IntVar,
    FloatVar,
    FreshTyInfer,
    FreshCtInferVar,
    UnaryOperator,
    BinaryOperator,
);

impl Relocate for Ty {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<Ty> {
        let kind = match self.kind() {
            TyKind::Unknown => TyKind::Unknown,
            TyKind::Never => TyKind::Never,
            TyKind::Unit(aliased_by) => TyKind::Unit(aliased_by.relocate(relocation)?),
            TyKind::Bool(aliased_by) => TyKind::Bool(aliased_by.relocate(relocation)?),
            TyKind::Char(aliased_by) => TyKind::Char(aliased_by.relocate(relocation)?),
            TyKind::Str(aliased_by) => TyKind::Str(aliased_by.relocate(relocation)?),
            TyKind::Integer(kind, aliased_by) => {
                TyKind::Integer(*kind, aliased_by.relocate(relocation)?)
            }
            TyKind::Float(kind, aliased_by) => {
                TyKind::Float(*kind, aliased_by.relocate(relocation)?)
            }
            TyKind::Adt(it) => TyKind::Adt(it.relocate(relocation)?),
            TyKind::Tuple(it) => TyKind::Tuple(it.relocate(relocation)?),
            TyKind::Array(it) => TyKind::Array(it.relocate(relocation)?),
            TyKind::Slice(it) => TyKind::Slice(it.relocate(relocation)?),
            TyKind::Reference(it) => TyKind::Reference(it.relocate(relocation)?),
            TyKind::Pointer(it) => TyKind::Pointer(it.relocate(relocation)?),
            TyKind::FunctionDef(it) => TyKind::FunctionDef(it.relocate(relocation)?),
            TyKind::FunctionPointer(it) => TyKind::FunctionPointer(it.relocate(relocation)?),
            TyKind::Closure(it) => TyKind::Closure(it.relocate(relocation)?),
            TyKind::TraitObject(it) => TyKind::TraitObject(it.relocate(relocation)?),
            TyKind::Anon(it) => TyKind::Anon(it.relocate(relocation)?),
            TyKind::TypeParameter(it) => TyKind::TypeParameter(it.relocate(relocation)?),
            TyKind::Projection(it) => TyKind::Projection(it.relocate(relocation)?),
            TyKind::Infer(it) => TyKind::Infer(it.relocate(relocation)?),
            TyKind::FreshInfer(it) => TyKind::FreshInfer(*it),
            TyKind::Placeholder(it) => TyKind::Placeholder(it.relocate(relocation)?),
        };
        Some(Ty::new(kind))
    }
}

relocate_struct!(TyAdt {
    item,
    type_arguments,
    region_arguments,
    const_arguments,
    aliased_by,
});
relocate_struct!(TyTuple { types, aliased_by });
relocate_struct!(TyArray {
    base,
    const_,
    aliased_by,
});
relocate_struct!(TySlice {
    element_type,
    aliased_by,
});
relocate_struct!(TyReference {
    referenced,
    mutability,
    region,
    aliased_by,
});
relocate_struct!(TyPointer {
    referenced,
    mutability,
    aliased_by,
});
relocate_struct!(FnSig {
    param_types,
    ret_type,
    unsafety,
});
relocate_struct!(TyFunctionDef {
    def,
    fn_sig,
    aliased_by,
});
relocate_struct!(TyFunctionPointer { fn_sig, aliased_by });
relocate_struct!(TyClosure {
    def,
    fn_sig,
    aliased_by,
});
relocate_struct!(TyTraitObject {
    traits,
    region,
    has_unresolved_bound,
    aliased_by,
});
relocate_struct!(TyAnon { definition, traits });
relocate_struct!(TyTypeParameter {
    parameter,
    trait_or_impl,
});
relocate_struct!(TyProjection {
    type_,
    trait_,
    target,
});
relocate_struct!(TyVar { id, origin });
relocate_struct!(TyPlaceholder { origin });

impl Relocate for AnyRsStructOrEnumItemElement {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<AnyRsStructOrEnumItemElement> {
        Some(match self {
            AnyRsStructOrEnumItemElement::StructItem(it) => {
                AnyRsStructOrEnumItemElement::StructItem(it.relocate(relocation)?)
            }
            AnyRsStructOrEnumItemElement::EnumItem(it) => {
                AnyRsStructOrEnumItemElement::EnumItem(it.relocate(relocation)?)
            }
        })
    }
}

impl Relocate for RsCallable {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<RsCallable> {
        Some(match self {
            RsCallable::Function(it) => RsCallable::Function(it.relocate(relocation)?),
            RsCallable::EnumVariant(it) => RsCallable::EnumVariant(it.relocate(relocation)?),
            RsCallable::StructItem(it) => RsCallable::StructItem(it.relocate(relocation)?),
        })
    }
}

impl Relocate for TypeParameter {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<TypeParameter> {
        Some(match self {
            TypeParameter::Self_ => TypeParameter::Self_,
            TypeParameter::Named(it) => TypeParameter::Named(it.relocate(relocation)?),
        })
    }
}

impl Relocate for TyInfer {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<TyInfer> {
        Some(match self {
            TyInfer::TyVar(it) => TyInfer::TyVar(it.relocate(relocation)?),
            TyInfer::IntVar(it) => TyInfer::IntVar(it.clone()),
            TyInfer::FloatVar(it) => TyInfer::FloatVar(it.clone()),
        })
    }
}

impl<E: Relocate> Relocate for BoundElement<E> {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<BoundElement<E>> {
        Some(BoundElement {
            element: self.element.relocate(relocation)?,
            subst: self.subst.relocate(relocation)?,
            assoc: self.assoc.relocate(relocation)?,
        })
    }
}

relocate_struct!(Substitution {
    type_subst,
    region_subst,
    const_subst,
});

impl Relocate for Region {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<Region> {
        Some(match self {
            Region::ReEarlyBound(it) => Region::ReEarlyBound(it.relocate(relocation)?),
            Region::ReStatic => Region::ReStatic,
            Region::ReUnknown => Region::ReUnknown,
        })
    }
}

relocate_struct!(ReEarlyBound { parameter });

impl Relocate for Const {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<Const> {
        let kind = match self.kind() {
            ConstKind::Value(it) => ConstKind::Value(it.relocate(relocation)?),
            ConstKind::ConstParameter(it) => ConstKind::ConstParameter(it.relocate(relocation)?),
            ConstKind::InferVar(it) => ConstKind::InferVar(it.relocate(relocation)?),
            ConstKind::FreshInferVar(it) => ConstKind::FreshInferVar(*it),
            ConstKind::Unevaluated(it) => ConstKind::Unevaluated(it.relocate(relocation)?),
            ConstKind::Unknown => ConstKind::Unknown,
        };
        Some(Const::new(kind))
    }
}

relocate_struct!(CtValue { expr });
relocate_struct!(CtConstParameter { parameter });
relocate_struct!(CtInferVar { id, origin });
relocate_struct!(CtUnevaluated { expr });

impl Relocate for ConstExpr {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<ConstExpr> {
        Some(match self {
            ConstExpr::Unary {
                operator,
                expr,
                expected_ty,
            } => ConstExpr::Unary {
                operator: *operator,
                expr: expr.relocate(relocation)?,
                expected_ty: expected_ty.relocate(relocation)?,
            },
            ConstExpr::Binary {
                left,
                operator,
                right,
                expected_ty,
            } => ConstExpr::Binary {
                left: left.relocate(relocation)?,
                operator: *operator,
                right: right.relocate(relocation)?,
                expected_ty: expected_ty.relocate(relocation)?,
            },
            ConstExpr::Constant {
                const_,
                expected_ty,
            } => ConstExpr::Constant {
                const_: const_.relocate(relocation)?,
                expected_ty: expected_ty.relocate(relocation)?,
            },
            ConstExpr::Value(value) => ConstExpr::Value(value.relocate(relocation)?),
            ConstExpr::Error => ConstExpr::Error,
        })
    }
}

impl Relocate for ConstExprValue {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<ConstExprValue> {
        Some(match self {
            ConstExprValue::Bool(value) => ConstExprValue::Bool(*value),
            ConstExprValue::Integer { value, expected_ty } => ConstExprValue::Integer {
                value: *value,
                expected_ty: expected_ty.relocate(relocation)?,
            },
            ConstExprValue::Float { value, expected_ty } => ConstExprValue::Float {
                value: *value,
                expected_ty: expected_ty.relocate(relocation)?,
            },
            ConstExprValue::Char(value) => ConstExprValue::Char(value.clone()),
            ConstExprValue::Str { value, expected_ty } => ConstExprValue::Str {
                value: value.clone(),
                expected_ty: expected_ty.relocate(relocation)?,
            },
        })
    }
}

relocate_struct!(ExpectedType { ty, coercable });
relocate_struct!(ResolvedPath { kind, subst });

impl Relocate for ResolvedPathKind {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<ResolvedPathKind> {
        Some(match self {
            ResolvedPathKind::Item {
                element,
                is_visible,
            } => ResolvedPathKind::Item {
                element: element.relocate(relocation)?,
                is_visible: *is_visible,
            },
            ResolvedPathKind::AssocItem { element, source } => ResolvedPathKind::AssocItem {
                element: element.relocate(relocation)?,
                source: source.relocate(relocation)?,
            },
        })
    }
}

relocate_struct!(InferredMethodCallInfo {
    resolve_variants,
    subst,
    type_,
});
relocate_struct!(MethodResolveVariant {
    name,
    element,
    self_ty,
    deref_count,
    source,
});

impl Relocate for TraitImplSource {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<TraitImplSource> {
        Some(match self {
            // The cached impl is bound to its handle, so only impls of other trees are kept.
            TraitImplSource::ExplicitImpl(cached_impl) => {
                let impl_ = &cached_impl.impl_;
                if impl_.tree_id() == relocation.tree_id() {
                    return None;
                }
                impl_.relocate(relocation)?;
                TraitImplSource::ExplicitImpl(Arc::clone(cached_impl))
            }
            TraitImplSource::TraitBound { value, is_inherent } => TraitImplSource::TraitBound {
                value: value.relocate(relocation)?,
                is_inherent: *is_inherent,
            },
            TraitImplSource::ProjectionBound(it) => {
                TraitImplSource::ProjectionBound(it.relocate(relocation)?)
            }
            TraitImplSource::Derived(it) => TraitImplSource::Derived(it.relocate(relocation)?),
            TraitImplSource::Object(it) => TraitImplSource::Object(it.relocate(relocation)?),
            TraitImplSource::Collapsed(it) => TraitImplSource::Collapsed(it.relocate(relocation)?),
            TraitImplSource::Trait(it) => TraitImplSource::Trait(it.relocate(relocation)?),
            TraitImplSource::Builtin(it) => TraitImplSource::Builtin(it.relocate(relocation)?),
        })
    }
}

relocate_struct!(Adjustment { target, kind });

impl Relocate for AdjustmentKind {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<AdjustmentKind> {
        Some(match self {
            AdjustmentKind::BorrowReference { region, mutability } => {
                AdjustmentKind::BorrowReference {
                    region: region.relocate(relocation)?,
                    mutability: *mutability,
                }
            }
            AdjustmentKind::NeverToAny
            | AdjustmentKind::Deref { .. }
            | AdjustmentKind::BorrowPointer { .. }
            | AdjustmentKind::ClosureFnPointer
            | AdjustmentKind::ReifyFnPointer
            | AdjustmentKind::UnsafeFnPointer
            | AdjustmentKind::MutToConstPointer
            | AdjustmentKind::Unsize => self.clone(),
        })
    }
}

impl Relocate for TypeError {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<TypeError> {
        Some(match self {
            TypeError::TypeMismatch { ty1, ty2 } => TypeError::TypeMismatch {
                ty1: ty1.relocate(relocation)?,
                ty2: ty2.relocate(relocation)?,
            },
            TypeError::ConstMismatch { const1, const2 } => TypeError::ConstMismatch {
                const1: const1.relocate(relocation)?,
                const2: const2.relocate(relocation)?,
            },
        })
    }
}

relocate_struct!(RsDiagnostic {
    element,
    end_element,
    kind,
});

/// The diagnostics type inference reports are relocated; values holding any other diagnostic
/// are recomputed instead.
impl Relocate for RsDiagnosticKind {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<RsDiagnosticKind> {
        Some(match self {
            RsDiagnosticKind::TypeError(it) => {
                RsDiagnosticKind::TypeError(it.relocate(relocation)?)
            }
            RsDiagnosticKind::DerefError { ty } => RsDiagnosticKind::DerefError {
                ty: ty.relocate(relocation)?,
            },
            RsDiagnosticKind::ExpectedFunction { call_expr } => {
                RsDiagnosticKind::ExpectedFunction {
                    call_expr: call_expr.relocate(relocation)?,
                }
            }
            RsDiagnosticKind::UnionExprWithWrongFieldCount { fixes } => {
                RsDiagnosticKind::UnionExprWithWrongFieldCount {
                    fixes: fixes.relocate(relocation)?,
                }
            }
            _ => return None,
        })
    }
}

relocate_struct!(TypeErrorDiagnostic {
    expected_ty,
    actual_ty,
    description,
});

impl Relocate for FixDescriptor {
    fn relocate(&self, relocation: &TreeRelocation) -> Option<FixDescriptor> {
        Some(match self {
            FixDescriptor::AddFeatureAttribute {
                feature_name,
                element,
            } => FixDescriptor::AddFeatureAttribute {
                feature_name: feature_name.clone(),
                element: element.relocate(relocation)?,
            },
            FixDescriptor::RemoveStructLiteralField {
                field,
                removing_field_name,
            } => FixDescriptor::RemoveStructLiteralField {
                field: field.relocate(relocation)?,
                removing_field_name: removing_field_name.clone(),
            },
            FixDescriptor::RemoveElement {
                element,
                removing_element_name,
            } => FixDescriptor::RemoveElement {
                element: element.relocate(relocation)?,
                removing_element_name: removing_element_name.clone(),
            },
            FixDescriptor::MakePublic {
                element,
                element_name,
                within_one_crate,
            } => FixDescriptor::MakePublic {
                element: element.relocate(relocation)?,
                element_name: element_name.clone(),
                within_one_crate: *within_one_crate,
            },
            FixDescriptor::AddMutable { binding } => FixDescriptor::AddMutable {
                binding: binding.relocate(relocation)?,
            },
            FixDescriptor::ConvertBlockToLoop { element } => FixDescriptor::ConvertBlockToLoop {
                element: element.relocate(relocation)?,
            },
            FixDescriptor::Ide(_) => return None,
        })
    }
}
