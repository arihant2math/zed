//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/CallInfo.kt

use rover_core::presentation::{RsPsiRendererRsTypeReferenceExt, TypeRenderingExt};
use rover_core::psi::element::{AnyRsElement, PsiElement, PsiNode};
use rover_core::psi::ext::{
    RsFieldsOwnerExt, RsFunctionExt, RsLambdaExprExt, RsNamedElement, RsReferenceElement,
    RsSelfParameterExt, RsStructItemExt, RsValueParameterExt,
};
use rover_core::types::extensions::{ExtensionsPsiElementExt, ExtensionsRsExprExt};
use rover_core::types::substitution::Substitution;
use rover_core::types::ty::{FnSig, Ty, TyKind};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{
    RsCallExpr, RsEnumVariant, RsFunction, RsLambdaExpr, RsLetDecl, RsMethodCall, RsPatBinding,
    RsPathExpr, RsStructItem, RsTypeReference,
};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;

/// The pattern text and the type of a parameter.
type FunctionLikeParameter = (Option<String>, Option<PsiNode<RsTypeReference>>);

/// The signature of the function, method, tuple struct, enum variant or closure a call refers
/// to, as shown by parameter hints.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CallInfo {
    pub method_name: Option<SmolStr>,
    /// `self`, `&self` or `&mut self`.
    pub self_parameter: Option<String>,
    pub parameters: Vec<Parameter>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Parameter {
    pub type_ref: Option<PsiNode<RsTypeReference>>,
    pub pattern: Option<String>,
    pub type_: Option<Ty>,
}

impl Parameter {
    pub fn new(
        type_ref: Option<PsiNode<RsTypeReference>>,
        pattern: Option<String>,
        type_: Option<Ty>,
    ) -> Parameter {
        Parameter {
            type_ref,
            pattern,
            type_,
        }
    }

    /// The inferred type of the argument, or the declared type of the parameter if the former
    /// is unknown, or `_`.
    pub fn render_type(&self, db: &RoverDb) -> String {
        match &self.type_ {
            Some(type_) if !type_.is_unknown() => type_.render(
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
                true,
                true,
                true,
            ),
            _ => match &self.type_ref {
                Some(type_ref) => {
                    type_ref.get_stub_only_text(db, &Substitution::empty(), true, true)
                }
                None => "_".to_owned(),
            },
        }
    }
}

impl CallInfo {
    fn new(
        method_name: Option<SmolStr>,
        self_parameter: Option<String>,
        parameters: Vec<Parameter>,
    ) -> CallInfo {
        CallInfo {
            method_name,
            self_parameter,
            parameters,
        }
    }

    fn from_function(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        parameters: Vec<Parameter>,
    ) -> CallInfo {
        let self_parameter = function.self_parameter(db).map(|self_parameter| {
            let mut text = String::new();
            if self_parameter.is_ref(db) {
                text.push('&');
            }
            if self_parameter.mutability(db).is_mut() {
                text.push_str("mut ");
            }
            text.push_str("self");
            text
        });
        CallInfo::new(function.name(db), self_parameter, parameters)
    }

    fn from_parameters(parameters: Vec<Parameter>) -> CallInfo {
        CallInfo::new(None, None, parameters)
    }

    pub fn resolve_rs_call_expr(db: &RoverDb, call: &PsiNode<RsCallExpr>) -> Option<CallInfo> {
        let callee = call.expr(db)?;
        let function = callee
            .cast::<RsPathExpr>()?
            .path(db)?
            .reference(db)?
            .resolve(db)?;
        let ty = callee.type_(db);
        let sig = fn_sig(&ty)?;

        match function.cast::<PsiNode<RsFunction>>() {
            Some(function) => Some(CallInfo::build_function_parameters(db, &function, sig)),
            None => CallInfo::build_function_like(db, &function, sig),
        }
    }

    pub fn resolve_rs_method_call(
        db: &RoverDb,
        method_call: &PsiNode<RsMethodCall>,
    ) -> Option<CallInfo> {
        let function = method_call
            .reference(db)?
            .resolve(db)?
            .cast::<PsiNode<RsFunction>>()?;
        let ty = method_call
            .inference(db)?
            .get_resolved_method_type(method_call)?;
        Some(CallInfo::build_function_parameters(
            db,
            &function,
            fn_sig(&ty)?,
        ))
    }

    fn build_function_like(db: &RoverDb, function: &AnyRsElement, ty: &FnSig) -> Option<CallInfo> {
        let parameters = CallInfo::get_function_like_parameters(db, function)?;
        Some(CallInfo::from_parameters(CallInfo::build_parameters(
            &ty.param_types,
            parameters,
        )))
    }

    /// The patterns and types of the parameters of an enum variant, a tuple struct or a closure
    /// bound by `let`.
    fn get_function_like_parameters(
        db: &RoverDb,
        element: &AnyRsElement,
    ) -> Option<Vec<FunctionLikeParameter>> {
        if let Some(variant) = element.cast::<PsiNode<RsEnumVariant>>() {
            return Some(
                variant
                    .positional_fields(db)
                    .iter()
                    .map(|field| (None, field.type_reference(db)))
                    .collect(),
            );
        }
        if let Some(struct_item) = element.cast::<PsiNode<RsStructItem>>() {
            if !struct_item.is_tuple_struct(db) {
                return None;
            }
            return Some(
                struct_item
                    .tuple_fields(db)?
                    .tuple_field_decl_list(db)
                    .iter()
                    .map(|field| (None, field.type_reference(db)))
                    .collect(),
            );
        }
        if let Some(binding) = element.cast::<PsiNode<RsPatBinding>>() {
            let decl = binding.ancestor_strict::<PsiNode<RsLetDecl>>(db)?;
            let lambda = decl.expr(db)?.cast::<RsLambdaExpr>()?;
            return Some(
                lambda
                    .value_parameters(db)
                    .iter()
                    .map(|parameter| {
                        let pattern = parameter
                            .pat_text(db)
                            .map_or_else(|| "_".to_owned(), |text| text.to_string());
                        (Some(pattern), parameter.type_reference(db))
                    })
                    .collect(),
            );
        }
        None
    }

    fn build_function_parameters(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        ty: &FnSig,
    ) -> CallInfo {
        let types = if function.is_method(db) {
            ty.param_types.get(1..).unwrap_or_default()
        } else {
            &ty.param_types
        };
        let parameters = function
            .value_parameters(db)
            .iter()
            .map(|parameter| {
                let pattern = parameter
                    .pat_text(db)
                    .map_or_else(|| "_".to_owned(), |text| text.to_string());
                (Some(pattern), parameter.type_reference(db))
            })
            .collect();
        CallInfo::from_function(db, function, CallInfo::build_parameters(types, parameters))
    }

    fn build_parameters(
        argument_types: &[Ty],
        parameters: Vec<FunctionLikeParameter>,
    ) -> Vec<Parameter> {
        argument_types
            .iter()
            .zip(parameters)
            .map(|(type_, (name, parameter_type))| {
                Parameter::new(parameter_type, name, Some(type_.clone()))
            })
            .collect()
    }
}

/// The signature of a function item, a function pointer or a closure type.
fn fn_sig(ty: &Ty) -> Option<&FnSig> {
    match ty.kind() {
        TyKind::FunctionDef(it) => Some(&it.fn_sig),
        TyKind::FunctionPointer(it) => Some(&it.fn_sig),
        TyKind::Closure(it) => Some(&it.fn_sig),
        _ => None,
    }
}
