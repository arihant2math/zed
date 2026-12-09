//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/utils/CallInfo.kt

use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::types::ty::{FnSig, Ty};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsCallExpr, RsFunction, RsMethodCall, RsTypeReference};
use smol_str::SmolStr;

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
        todo!()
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
        todo!()
    }

    fn from_parameters(parameters: Vec<Parameter>) -> CallInfo {
        CallInfo::new(None, None, parameters)
    }

    pub fn resolve_rs_call_expr(db: &RoverDb, call: &PsiNode<RsCallExpr>) -> Option<CallInfo> {
        todo!()
    }

    pub fn resolve_rs_method_call(
        db: &RoverDb,
        method_call: &PsiNode<RsMethodCall>,
    ) -> Option<CallInfo> {
        todo!()
    }

    fn build_function_like(db: &RoverDb, function: &AnyRsElement, ty: &FnSig) -> Option<CallInfo> {
        todo!()
    }

    /// The patterns and types of the parameters of an enum variant, a tuple struct or a closure
    /// bound by `let`.
    fn get_function_like_parameters(
        db: &RoverDb,
        element: &AnyRsElement,
    ) -> Option<Vec<(Option<String>, Option<PsiNode<RsTypeReference>>)>> {
        todo!()
    }

    fn build_function_parameters(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        ty: &FnSig,
    ) -> CallInfo {
        todo!()
    }

    fn build_parameters(
        argument_types: &[Ty],
        parameters: Vec<(Option<String>, Option<PsiNode<RsTypeReference>>)>,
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
