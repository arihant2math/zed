//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/refactoring/implementMembers/ImplementMembersFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_core::psi::generated_accessors::*;
use rover_syntax::generated::nodes::RsImplItem;

use crate::framework::action::{ActionContext, LocalQuickFix};
use crate::refactoring::implement_members::impl_::{
    generate_missing_trait_members, generate_trait_members,
};

/// Adds unimplemented methods and associated types to an impl block.
#[derive(Debug, Clone)]
pub struct ImplementMembersFix {
    impl_: PsiNode<RsImplItem>,
}

impl ImplementMembersFix {
    pub fn new(impl_body: PsiNode<RsImplItem>) -> ImplementMembersFix {
        ImplementMembersFix { impl_: impl_body }
    }
}

impl LocalQuickFix for ImplementMembersFix {
    fn family_name(&self) -> String {
        RsBundle::message("intention.name.implement.members", &[])
    }

    fn apply(&self, ctx: &mut ActionContext<'_>) {
        match ctx.ui.as_deref_mut() {
            Some(ui) => generate_trait_members(
                ctx.db,
                &self.impl_,
                ctx.editor.as_deref_mut(),
                ui,
                &mut ctx.transaction,
            ),
            None => {
                let Some(trait_ref) = self.impl_.trait_ref(ctx.db) else {
                    return;
                };
                generate_missing_trait_members(ctx, &self.impl_, &trait_ref);
            }
        }
    }

    fn starts_in_write_action(&self) -> bool {
        false
    }
}
