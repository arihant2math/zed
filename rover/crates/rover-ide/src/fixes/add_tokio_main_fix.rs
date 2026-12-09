//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddTokioMainFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::PsiNode;
use rover_syntax::generated::nodes::RsFunction;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// The `tokio` features `#[tokio::main]` needs.
const REQUIRED_TOKIO_FEATURES: &[&str] = &["rt", "rt-multi-thread", "macros"];

/// Makes `main` async, adds `#[tokio::main]` to it and the `tokio` dependency to the crate.
#[derive(Debug, Clone)]
pub struct AddTokioMainFix {
    function: PsiNode<RsFunction>,
}

impl AddTokioMainFix {
    pub fn new(function: PsiNode<RsFunction>) -> AddTokioMainFix {
        AddTokioMainFix { function }
    }
}

impl RsQuickFixBase for AddTokioMainFix {
    type Element = PsiNode<RsFunction>;

    fn element(&self) -> &PsiNode<RsFunction> {
        &self.function
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.name.add.tokio.main", &[])
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.tokio.main", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsFunction>) {
        todo!()
    }
}
