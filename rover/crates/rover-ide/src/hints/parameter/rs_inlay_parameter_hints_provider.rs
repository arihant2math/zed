//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/parameter/RsInlayParameterHintsProvider.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::ext::{
    RsFunctionExt, RsNamedElement, RsQualifiedNamedElementExt, RsReferenceElement,
    RsValueParameterExt,
};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr, RsFunction, RsMethodCall};

use crate::hints::parameter::rs_inlay_parameter_hints::{
    InlayHintOption, InlayInfo, RsInlayParameterHints,
};

/// The method a hint is shown for, IntelliJ's `HintInfo.MethodInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MethodInfo {
    pub full_method_name: String,
    pub param_names: Vec<String>,
}

/// What a hint stands for, IntelliJ's `HintInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum HintInfo {
    MethodInfo(MethodInfo),
    OptionInfo(InlayHintOption),
}

/// A provider of parameter name hints, IntelliJ's `InlayParameterHintsProvider`.
pub trait InlayParameterHintsProvider {
    fn supported_options(&self) -> Vec<InlayHintOption>;

    fn default_black_list(&self) -> Vec<String>;

    fn hint_info(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> Option<HintInfo>;

    /// `smart` is the value of [`RsInlayParameterHints::SMART_OPTION`].
    fn parameter_hints(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
        smart: bool,
    ) -> Vec<InlayInfo>;

    fn inlay_presentation(&self, inlay_text: &str) -> String;

    fn blacklist_explanation_html(&self) -> String;
}

pub struct RsInlayParameterHintsProvider;

impl RsInlayParameterHintsProvider {
    fn resolve_rs_call_expr(db: &RoverDb, call: &PsiNode<RsCallExpr>) -> Option<MethodInfo> {
        let RsExpr::PathExpr(path_expr) = call.syntax_node(db).expr()? else {
            return None;
        };
        let function = PsiNode::new(path_expr)
            .path(db)?
            .reference(db)?
            .resolve(db)?
            .cast::<PsiNode<RsFunction>>()?;
        let parameters = function
            .value_parameters(db)
            .iter()
            .map(|it| it.pat_text(db).map_or_else(|| "_".to_owned(), String::from))
            .collect();
        Self::create_method_info(db, &function, parameters)
    }

    fn resolve_rs_method_call(
        db: &RoverDb,
        method_call: &PsiNode<RsMethodCall>,
    ) -> Option<MethodInfo> {
        let function = method_call
            .reference(db)?
            .resolve(db)?
            .cast::<PsiNode<RsFunction>>()?;
        let mut parameters: Vec<String> = function
            .self_parameter(db)
            .and_then(|it| it.name(db))
            .map(String::from)
            .into_iter()
            .collect();
        parameters.extend(
            function
                .value_parameters(db)
                .iter()
                .map(|it| it.pat_text(db).map_or_else(|| "_".to_owned(), String::from)),
        );
        Self::create_method_info(db, &function, parameters)
    }

    fn create_method_info(
        db: &RoverDb,
        function: &PsiNode<RsFunction>,
        parameters: Vec<String>,
    ) -> Option<MethodInfo> {
        let full_method_name = function.qualified_name(db)?;
        Some(MethodInfo {
            full_method_name,
            param_names: parameters,
        })
    }
}

impl InlayParameterHintsProvider for RsInlayParameterHintsProvider {
    fn supported_options(&self) -> Vec<InlayHintOption> {
        vec![RsInlayParameterHints::SMART_OPTION]
    }

    fn default_black_list(&self) -> Vec<String> {
        Vec::new()
    }

    fn hint_info(&self, db: &RoverDb, element: &PsiNode<RsNode>) -> Option<HintInfo> {
        let info = match element.kind() {
            SyntaxKind::CALL_EXPR => Self::resolve_rs_call_expr(db, &element.cast::<RsCallExpr>()?),
            SyntaxKind::METHOD_CALL => {
                Self::resolve_rs_method_call(db, &element.cast::<RsMethodCall>()?)
            }
            _ => None,
        };
        info.map(HintInfo::MethodInfo)
    }

    fn parameter_hints(
        &self,
        db: &RoverDb,
        element: &PsiNode<RsNode>,
        smart: bool,
    ) -> Vec<InlayInfo> {
        RsInlayParameterHints::provide_hints(db, element, smart)
    }

    fn inlay_presentation(&self, inlay_text: &str) -> String {
        inlay_text.to_owned()
    }

    fn blacklist_explanation_html(&self) -> String {
        RsBundle::message("code.vision.disable.hints.message", &[])
    }
}
