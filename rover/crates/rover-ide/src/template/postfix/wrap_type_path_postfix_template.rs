//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/template/postfix/WrapTypePathPostfixTemplate.kt

use rover_core::psi::element::{PsiNode, RsNode};

use crate::framework::ActionContext;
use crate::template::postfix::{
    PostfixTemplateExpressionSelector, PostfixTemplateWithExpressionSelector, RsTypeParentsSelector,
};

/// Wraps a type into `Wrapper<type>` and lets the user complete the wrapper name.
pub struct WrapTypePathPostfixTemplate {
    selector: RsTypeParentsSelector,
}

impl WrapTypePathPostfixTemplate {
    pub fn new() -> WrapTypePathPostfixTemplate {
        WrapTypePathPostfixTemplate {
            selector: RsTypeParentsSelector::new(),
        }
    }
}

impl PostfixTemplateWithExpressionSelector for WrapTypePathPostfixTemplate {
    fn presentable_name(&self) -> &str {
        "wrap"
    }

    fn example(&self) -> &str {
        "$wrapper$<path>"
    }

    fn selector(&self) -> &dyn PostfixTemplateExpressionSelector {
        &self.selector
    }

    /// Replaces the type reference with `Wrapper<type>`, runs a template completing the wrapper
    /// name and, unless the template is cancelled, moves the caret after the closing `>`.
    fn expand_for_choose_expression(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        todo!()
    }
}
