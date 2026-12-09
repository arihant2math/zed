//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/DeriveCopyFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsPathExpr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Derives `Copy`, and `Clone` if it is not implemented, for the type of a moved value.
#[derive(Debug, Clone)]
pub struct DeriveCopyFix {
    element: PsiNode<RsPathExpr>,
}

impl DeriveCopyFix {
    fn new(element: PsiNode<RsPathExpr>) -> DeriveCopyFix {
        DeriveCopyFix { element }
    }

    /// The fix for `element` if it is a path to a value of a workspace struct or enum whose
    /// fields are all `Copy`.
    pub fn create_if_compatible(db: &RoverDb, element: &AnyRsElement) -> Option<DeriveCopyFix> {
        todo!()
    }
}

impl RsQuickFixBase for DeriveCopyFix {
    type Element = PsiNode<RsPathExpr>;

    fn element(&self) -> &PsiNode<RsPathExpr> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.derive.copy.trait", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsPathExpr>) {
        todo!()
    }
}
