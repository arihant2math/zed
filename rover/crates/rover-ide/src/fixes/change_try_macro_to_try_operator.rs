//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeTryMacroToTryOperator.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsMacroCall;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Replaces `try!(expr)` with `expr?`.
#[derive(Debug, Clone)]
pub struct ChangeTryMacroToTryOperator {
    element: PsiNode<RsMacroCall>,
}

impl ChangeTryMacroToTryOperator {
    pub fn new(element: PsiNode<RsMacroCall>) -> ChangeTryMacroToTryOperator {
        ChangeTryMacroToTryOperator { element }
    }
}

impl RsQuickFixBase for ChangeTryMacroToTryOperator {
    type Element = PsiNode<RsMacroCall>;

    fn element(&self) -> &PsiNode<RsMacroCall> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.change.try.to", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMacroCall>) {
        todo!()
    }
}
