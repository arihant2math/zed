//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/hints/parameter/RsInlayParameterHints.kt

use rover_base::text::TextSize;
use rover_core::psi::element::{PsiElement, PsiNode, RsNode};
use rover_db::RoverDb;
use rover_syntax::generated::SyntaxKind;
use rover_syntax::generated::nodes::RsExpr;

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
        todo!()
    }

    fn find_expanded_element(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<PsiNode<RsNode>> {
        todo!()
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
