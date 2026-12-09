//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/parameter/RsInlayParameterHints.kt

use rover_base::text::TextSize;
use rover_core::presentation::RsPsiRendererRsTypeReferenceExt;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_core::types::substitution::Substitution;
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr, RsMethodCall, RsValueArgumentList};

use crate::hints::type_::RsInlayTypeHintsProviderExt;
use crate::utils::call_info::CallInfo;

/// A hint to show before the offset `offset`, IntelliJ's `InlayInfo`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct InlayInfo {
    pub text: String,
    pub offset: TextSize,
}

impl InlayInfo {
    pub fn new(text: impl Into<String>, offset: TextSize) -> InlayInfo {
        InlayInfo {
            text: text.into(),
            offset,
        }
    }
}

/// A boolean setting of an inlay hints provider, IntelliJ's `Option`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InlayHintOption {
    pub id: &'static str,
    /// The `RsBundle` key of the name of the option.
    pub name_key: &'static str,
    pub default_value: bool,
}

pub struct RsInlayParameterHints;

impl RsInlayParameterHints {
    pub const SMART_OPTION: InlayHintOption = InlayHintOption {
        id: "SMART_HINTS",
        name_key: "settings.rust.inlay.parameter.hints.only.smart",
        default_value: true,
    };

    /// The parameter name hints of the call `elem`. `smart` is the value of
    /// [`RsInlayParameterHints::SMART_OPTION`].
    pub fn provide_hints(db: &RoverDb, elem: &PsiNode<RsNode>, smart: bool) -> Vec<InlayInfo> {
        let Some(element_expanded) = Self::find_expanded_element(db, elem) else {
            return Vec::new();
        };
        let call_info = match element_expanded.kind() {
            SyntaxKind::CALL_EXPR => element_expanded
                .cast::<RsCallExpr>()
                .and_then(|call| CallInfo::resolve_rs_call_expr(db, &call)),
            SyntaxKind::METHOD_CALL => element_expanded
                .cast::<RsMethodCall>()
                .and_then(|call| CallInfo::resolve_rs_method_call(db, &call)),
            _ => None,
        };
        let Some(call_info) = call_info else {
            return Vec::new();
        };

        let Some(value_argument_list) = elem.child_of_type::<PsiNode<RsValueArgumentList>>(db)
        else {
            return Vec::new();
        };
        let mut names = Vec::new();
        if let Some(self_parameter) = &call_info.self_parameter
            && elem.kind() == SyntaxKind::CALL_EXPR
        {
            names.push(self_parameter.clone());
        }
        names.extend(call_info.parameters.iter().map(|it| {
            it.pattern.clone().unwrap_or_else(|| {
                it.type_ref
                    .as_ref()
                    .map(|type_ref| {
                        type_ref.get_stub_only_text(db, &Substitution::empty(), true, true)
                    })
                    .unwrap_or_else(|| "_".to_owned())
            })
        }));
        let hints: Vec<(String, PsiNode<RsExpr>)> = names
            .into_iter()
            .zip(
                value_argument_list
                    .syntax_node(db)
                    .expr_list()
                    .map(PsiNode::new),
            )
            .collect();

        if smart {
            if Self::only_one_param(&hints, &call_info, elem) {
                if call_info
                    .method_name
                    .as_ref()
                    .is_none_or(|name| name.starts_with("set_"))
                {
                    return Vec::new();
                }
                if call_info.method_name.as_deref()
                    == call_info
                        .parameters
                        .first()
                        .and_then(|it| it.pattern.as_deref())
                {
                    return Vec::new();
                }
                if hints
                    .last()
                    .is_some_and(|(_, arg)| arg.kind() == SyntaxKind::LAMBDA_EXPR)
                {
                    return Vec::new();
                }
            }
            if hints.iter().all(|(hint, _)| hint == "_") {
                return Vec::new();
            }
            return hints
                .iter()
                .filter(|(hint, arg)| !arg.text(db).ends_with(hint.as_str()))
                .map(|(hint, arg)| InlayInfo::new(format!("{hint}:"), arg.text_range().start()))
                .collect();
        }
        hints
            .iter()
            .map(|(hint, arg)| InlayInfo::new(format!("{hint}:"), arg.text_range().start()))
            .collect()
    }

    fn find_expanded_element(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>> {
        let value_argument_list = match element.kind() {
            SyntaxKind::CALL_EXPR => element
                .cast::<RsCallExpr>()?
                .syntax_node(db)
                .value_argument_list()?,
            SyntaxKind::METHOD_CALL => element
                .cast::<RsMethodCall>()?
                .syntax_node(db)
                .value_argument_list()?,
            _ => return None,
        };
        let value_argument_list = PsiNode::new(value_argument_list);
        let expanded = value_argument_list
            .find_expanded_by_leaf(db, None, |it| it.syntax_node(db).lparen())?;
        if expanded == value_argument_list {
            return Some(element.clone());
        }
        if expanded.syntax_node(db).expr_list().count()
            != value_argument_list.syntax_node(db).expr_list().count()
        {
            return None;
        }
        expanded
            .parent(db)
            .filter(|parent| parent.kind() == element.kind())
    }

    fn only_one_param(
        hints: &[(String, PsiNode<RsExpr>)],
        call_info: &CallInfo,
        elem: &PsiNode<RsNode>,
    ) -> bool {
        let has_self_argument =
            call_info.self_parameter.is_some() && elem.kind() == SyntaxKind::CALL_EXPR;
        if has_self_argument {
            hints.len() == 2
        } else {
            hints.len() == 1
        }
    }
}
