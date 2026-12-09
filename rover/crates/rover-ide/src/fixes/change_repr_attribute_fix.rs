//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ChangeReprAttributeFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::types::ty::Ty;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsEnumItem;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Changes the representation of an enum to the integer type of a discriminant:
///
/// ```text
/// enum Foo {
///     FooVariant = 1u16 // Error: expected `isize`, found `u16`
/// }
/// ```
///
/// becomes
///
/// ```text
/// #[repr(u16)]
/// enum Foo {
///     FooVariant = 1u16
/// }
/// ```
#[derive(Debug, Clone)]
pub struct ChangeReprAttributeFix {
    element: AnyRsElement,
    actual_ty: String,
    text: String,
}

impl ChangeReprAttributeFix {
    pub fn new(element: AnyRsElement, enum_name: &str, actual_ty: String) -> ChangeReprAttributeFix {
        let text = RsBundle::message(
            "intention.name.change.representation.enum.to.repr",
            &[&enum_name, &actual_ty],
        );
        ChangeReprAttributeFix {
            element,
            actual_ty,
            text,
        }
    }

    /// The enum whose discriminant `element` is.
    fn find_enum_owner(db: &RoverDb, element: &AnyRsElement) -> Option<PsiNode<RsEnumItem>> {
        todo!()
    }

    /// The fix for `element`, a discriminant of a workspace enum, if `actual_ty` is an integer
    /// type.
    pub fn create_if_compatible(
        db: &RoverDb,
        element: &AnyRsElement,
        actual_ty: &Ty,
    ) -> Option<ChangeReprAttributeFix> {
        todo!()
    }
}

impl RsQuickFixBase for ChangeReprAttributeFix {
    type Element = AnyRsElement;

    fn element(&self) -> &AnyRsElement {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.change.repr.attribute", &[])
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsElement) {
        todo!()
    }
}
