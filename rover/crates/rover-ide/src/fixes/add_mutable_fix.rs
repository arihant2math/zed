//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddMutableFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsNamedElement, PsiNode};
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsExpr;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Makes a binding or `self` mutable.
#[derive(Debug, Clone)]
pub struct AddMutableFix {
    binding: AnyRsNamedElement,
    text: String,
}

impl AddMutableFix {
    pub fn new(db: &RoverDb, binding: AnyRsNamedElement) -> AddMutableFix {
        let text = AddMutableFix::fix_text(db, &binding);
        AddMutableFix { binding, text }
    }

    /// "Make `name` mutable".
    fn fix_text(db: &RoverDb, binding: &AnyRsNamedElement) -> String {
        todo!()
    }

    pub fn mutable(&self) -> bool {
        true
    }

    /// The fix for the declaration `expr` refers to if it is `self` or a by-value binding that
    /// is a parameter or does not hold a reference.
    pub fn create_if_compatible(db: &RoverDb, expr: &PsiNode<RsExpr>) -> Option<AddMutableFix> {
        todo!()
    }
}

impl RsQuickFixBase for AddMutableFix {
    type Element = AnyRsNamedElement;

    fn element(&self) -> &AnyRsNamedElement {
        &self.binding
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.make.mutable", &[])
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsNamedElement) {
        update_mutable(ctx, element, self.mutable());
    }
}

/// Makes `binding`, a pattern binding or `self`, mutable or immutable. A parameter of a
/// reference type gets a reference of the requested mutability instead.
pub fn update_mutable(ctx: &mut ActionContext<'_>, binding: &AnyRsNamedElement, mutable: bool) {
    todo!()
}
