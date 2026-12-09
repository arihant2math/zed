//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveVariableFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::{RsPatBinding, RsPatIdent};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes a variable. Its initializer is kept as an expression statement if it may have side
/// effects.
#[derive(Debug, Clone)]
pub struct RemoveVariableFix {
    binding: PsiNode<RsPatBinding>,
    binding_name: String,
}

impl RemoveVariableFix {
    pub fn new(binding: PsiNode<RsPatBinding>, binding_name: String) -> RemoveVariableFix {
        RemoveVariableFix {
            binding,
            binding_name,
        }
    }
}

impl RsQuickFixBase for RemoveVariableFix {
    type Element = PsiNode<RsPatBinding>;

    fn element(&self) -> &PsiNode<RsPatBinding> {
        &self.binding
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.remove.variable", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.remove.variable", &[&self.binding_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsPatBinding>) {
        todo!()
    }
}

/// Deletes the `let` declaration of `pat`, keeping its initializer if it has side effects.
fn delete_variable(ctx: &mut ActionContext<'_>, pat: &PsiNode<RsPatIdent>) {
    todo!()
}
