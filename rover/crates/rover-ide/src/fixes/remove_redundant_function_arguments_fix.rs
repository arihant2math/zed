//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveRedundantFunctionArgumentsFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsValueArgumentList;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes the arguments of a call beyond the first `expected_count`.
#[derive(Debug, Clone)]
pub struct RemoveRedundantFunctionArgumentsFix {
    element: PsiNode<RsValueArgumentList>,
    expected_count: usize,
}

impl RemoveRedundantFunctionArgumentsFix {
    pub fn new(
        element: PsiNode<RsValueArgumentList>,
        expected_count: usize,
    ) -> RemoveRedundantFunctionArgumentsFix {
        RemoveRedundantFunctionArgumentsFix {
            element,
            expected_count,
        }
    }
}

impl RsQuickFixBase for RemoveRedundantFunctionArgumentsFix {
    type Element = PsiNode<RsValueArgumentList>;

    fn element(&self) -> &PsiNode<RsValueArgumentList> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.redundant.arguments", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsValueArgumentList>) {
        todo!()
    }
}
