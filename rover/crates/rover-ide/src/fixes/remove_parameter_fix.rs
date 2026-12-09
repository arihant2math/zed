//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveParameterFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_syntax::generated::nodes::{RsFunction, RsPatBinding};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes a parameter of a function and the corresponding argument of all its calls.
#[derive(Debug, Clone)]
pub struct RemoveParameterFix {
    binding: PsiNode<RsPatBinding>,
    binding_name: String,
}

impl RemoveParameterFix {
    pub fn new(binding: PsiNode<RsPatBinding>, binding_name: String) -> RemoveParameterFix {
        RemoveParameterFix {
            binding,
            binding_name,
        }
    }
}

impl RsQuickFixBase for RemoveParameterFix {
    type Element = PsiNode<RsPatBinding>;

    fn element(&self) -> &PsiNode<RsPatBinding> {
        &self.binding
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.remove.parameter", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.parameter", &[&self.binding_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsPatBinding>) {
        todo!()
    }
}

/// Removes the argument for the parameter `parameter_index` of `function` from `calls`, its
/// calls and method calls. A UFCS call of a method passes `self` as the first argument.
fn remove_arguments(
    ctx: &mut ActionContext<'_>,
    function: &PsiNode<RsFunction>,
    calls: &[PsiNode<RsNode>],
    parameter_index: usize,
) {
    todo!()
}
