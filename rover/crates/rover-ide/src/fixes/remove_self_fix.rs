//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/RemoveSelfFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsFunction;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Removes the `self` parameter of a function of an impl or a trait.
#[derive(Debug, Clone)]
pub struct RemoveSelfFix {
    function: PsiNode<RsFunction>,
    element_name: &'static str,
}

impl RemoveSelfFix {
    pub fn new(db: &RoverDb, function: PsiNode<RsFunction>) -> RemoveSelfFix {
        let element_name = RemoveSelfFix::element_name(db, &function);
        RemoveSelfFix {
            function,
            element_name,
        }
    }

    /// `function` for a function of an impl, `trait` otherwise.
    fn element_name(db: &RoverDb, function: &PsiNode<RsFunction>) -> &'static str {
        todo!()
    }
}

impl RsQuickFixBase for RemoveSelfFix {
    type Element = PsiNode<RsFunction>;

    fn element(&self) -> &PsiNode<RsFunction> {
        &self.function
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.remove.self.from", &[&self.element_name])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.family.name.remove.self.from", &[&self.element_name])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsFunction>) {
        todo!()
    }
}
