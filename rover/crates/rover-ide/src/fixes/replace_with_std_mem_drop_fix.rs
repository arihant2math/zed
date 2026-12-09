//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ReplaceWithStdMemDropFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_syntax::generated::nodes::{RsCallExpr, RsExpr};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces an explicit `Drop::drop` call, `Foo::drop(&mut x)` or `x.drop()`, with
/// `std::mem::drop(x)`.
#[derive(Debug, Clone)]
pub struct ReplaceWithStdMemDropFix {
    call: PsiNode<RsNode>,
}

impl ReplaceWithStdMemDropFix {
    pub fn new(call: PsiNode<RsNode>) -> ReplaceWithStdMemDropFix {
        ReplaceWithStdMemDropFix { call }
    }

    fn create_std_mem_drop_call(&self, psi_factory: &RsPsiFactory, args: &[RsExpr]) -> RsCallExpr {
        todo!()
    }
}

impl RsQuickFixBase for ReplaceWithStdMemDropFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.call
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.replace.with.std.mem.drop", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        todo!()
    }
}
