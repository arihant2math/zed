//! Ported from intellij-rust: src/main/kotlin/org/rust/lang/core/thir/Thir.kt

use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsConstant, RsFunction};

use crate::mir::UtilsPsiElementExt;
use crate::psi::element::{AnyRsInferenceContextOwner, PsiNode};
use crate::psi::ext::*;
use crate::thir::{ImplicitSelfKind, MirrorContext, ThirExpr, ThirParam, ThirPat};
use crate::types::extensions::ExtensionsRsPatExt;
use crate::types::infer::TypeInferenceWalkerRsSelfParameterExt;

#[derive(Debug, Clone)]
pub struct Thir {
    pub expr: ThirExpr,
    pub params: Vec<ThirParam>,
}

impl Thir {
    pub fn from_rs_constant(
        db: &RoverDb,
        constant: &PsiNode<RsConstant>,
    ) -> Result<Thir, ThirError> {
        let body = constant
            .expr(db)
            .ok_or_else(|| malformed("Could not get expression of constant"))?;
        let owner = AnyRsInferenceContextOwner::from(constant.clone());
        let expr = MirrorContext::new(db, &owner).mirror_expr(&body, body.as_span())?;
        Ok(Thir {
            expr,
            params: Vec::new(),
        })
    }

    pub fn from_rs_function(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
    ) -> Result<Thir, ThirError> {
        let body = function
            .block(db)
            .ok_or_else(|| malformed("Could not get block of function"))?;
        let owner = AnyRsInferenceContextOwner::from(function.clone());
        let expr = MirrorContext::new(db, &owner).mirror_block(
            &body,
            function.norm_return_type(db),
            body.as_span(),
        )?;
        let params = Thir::explicit_params(db, function)?;
        Ok(Thir { expr, params })
    }

    fn explicit_params(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
    ) -> Result<Vec<ThirParam>, ThirError> {
        let params = function
            .value_parameter_list(db)
            .ok_or_else(|| malformed("Could not get function's parameters"))?;
        let mut result = Vec::new();
        if let Some(self_) = params.self_parameter(db) {
            let self_kind =
                Some(ImplicitSelfKind::from(db, &self_)).filter(|kind| kind.has_implicit_self());
            let ty_span = if self_.syntax_node(db).colon().is_some() {
                let type_reference = self_
                    .type_reference(db)
                    .ok_or_else(|| malformed("Could not get self parameter's type"))?;
                Some(type_reference.as_span())
            } else {
                None
            };
            result.push(ThirParam {
                pat: Some(ThirPat::from_rs_self_parameter(db, &self_)),
                ty: self_.type_of_value(db),
                ty_span,
                self_kind,
            });
        }
        for param in params.value_parameter_list(db) {
            let type_reference = param
                .type_reference(db)
                .ok_or_else(|| malformed("Could not get parameter's type"))?;
            let ty_span = Some(type_reference.as_span());
            let pat = param
                .syntax_node(db)
                .pat()
                .map(PsiNode::new)
                .ok_or_else(|| malformed("Could not extract pat from parameter"))?;
            result.push(ThirParam {
                pat: Some(ThirPat::from_rs_pat(db, &pat)?),
                ty: pat.type_(db),
                ty_span,
                self_kind: None,
            });
        }
        Ok(result)
    }
}

fn malformed(message: &str) -> ThirError {
    ThirError::Malformed(message.to_owned())
}

/// THIR can't be built for a body: either it uses a construct that isn't supported yet, or the
/// code is malformed (unresolved references, missing children, unexpected types).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ThirError {
    #[error("not implemented: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Malformed(String),
}
