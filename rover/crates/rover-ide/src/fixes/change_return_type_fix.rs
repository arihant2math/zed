//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeReturnTypeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::AnyRsElement;
use rover_core::psi::ext::AnyRsFunctionOrLambda;
use rover_core::types::ty::Ty;
use rover_db::RoverDb;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Changes the return type of the function or closure a returned expression belongs to into
/// the type of the expression.
#[derive(Debug, Clone)]
pub struct ChangeReturnTypeFix {
    element: AnyRsElement,
    actual_ty: Ty,
    text: String,
}

impl ChangeReturnTypeFix {
    fn new(db: &RoverDb, element: AnyRsElement, actual_ty: Ty) -> ChangeReturnTypeFix {
        let text = ChangeReturnTypeFix::fix_text(db, &element, &actual_ty);
        ChangeReturnTypeFix {
            element,
            actual_ty,
            text,
        }
    }

    /// "Change return type of function 'foo' to `T`", naming the kind of the callable owner.
    fn fix_text(db: &RoverDb, element: &AnyRsElement, actual_ty: &Ty) -> String {
        todo!()
    }

    fn find_callable_owner(db: &RoverDb, element: &AnyRsElement) -> Option<AnyRsFunctionOrLambda> {
        todo!()
    }

    /// The fix for `element`, of type `actual_ty`, if it is returned (by `return` or as the
    /// tail expression) from a workspace function that does not override a trait function, or
    /// from a closure with an explicit return type.
    pub fn create_if_compatible(
        db: &RoverDb,
        element: &AnyRsElement,
        actual_ty: &Ty,
    ) -> Option<ChangeReturnTypeFix> {
        todo!()
    }
}

impl RsQuickFixBase for ChangeReturnTypeFix {
    type Element = AnyRsElement;

    fn element(&self) -> &AnyRsElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.change.return.type", &[])
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        todo!()
    }
}
