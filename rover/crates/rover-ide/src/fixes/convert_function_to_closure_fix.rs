//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ConvertFunctionToClosureFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsFunction;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::intentions::convert_function_to_closure_intention::ConvertFunctionToClosureIntention;

/// Converts a local function into a closure.
#[derive(Debug, Clone)]
pub struct ConvertFunctionToClosureFix {
    function: PsiNode<RsFunction>,
}

impl ConvertFunctionToClosureFix {
    pub fn new(function: PsiNode<RsFunction>) -> ConvertFunctionToClosureFix {
        ConvertFunctionToClosureFix { function }
    }
}

impl RsQuickFixBase for ConvertFunctionToClosureFix {
    type Element = PsiNode<RsFunction>;

    fn element(&self) -> &PsiNode<RsFunction> {
        &self.function
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.convert.function.to.closure", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsFunction>) {
        ConvertFunctionToClosureIntention.do_invoke(ctx, element);
    }
}
