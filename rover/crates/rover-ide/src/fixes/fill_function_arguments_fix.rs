//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/FillFunctionArgumentsFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{PsiNode, RsNode};
use rover_core::types::ty::Ty;
use rover_db::RoverDb;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Inserts default values for the missing arguments of a call and lets the user edit them.
#[derive(Debug, Clone)]
pub struct FillFunctionArgumentsFix {
    element: PsiNode<RsNode>,
}

impl FillFunctionArgumentsFix {
    pub fn new(element: PsiNode<RsNode>) -> FillFunctionArgumentsFix {
        FillFunctionArgumentsFix { element }
    }
}

impl RsQuickFixBase for FillFunctionArgumentsFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn text(&self) -> String {
        RsBundle::message("intention.name.fill.missing.arguments", &[])
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        todo!()
    }
}

/// The parameter types of the function called by `element`, a call or a method call; the
/// `self` parameter of a method is skipped.
fn get_parameter_types(db: &RoverDb, element: &PsiNode<RsNode>) -> Option<Vec<Ty>> {
    todo!()
}
