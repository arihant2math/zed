//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/ImplementDisplayFix.kt

use rover_core::types::ty::AnyRsStructOrEnumItemElement;
use rover_db::RoverDb;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;

/// Adds an `impl Display` for a struct or an enum, importing `Display` if needed, and generates
/// its members.
#[derive(Debug, Clone)]
pub struct ImplementDisplayFix {
    adt: AnyRsStructOrEnumItemElement,
    text: String,
}

impl ImplementDisplayFix {
    pub fn new(db: &RoverDb, adt: AnyRsStructOrEnumItemElement) -> ImplementDisplayFix {
        let text = ImplementDisplayFix::fix_text(db, &adt);
        ImplementDisplayFix { adt, text }
    }

    /// "Implement `Display` trait for `name`".
    fn fix_text(db: &RoverDb, adt: &AnyRsStructOrEnumItemElement) -> String {
        todo!()
    }
}

impl RsQuickFixBase for ImplementDisplayFix {
    type Element = AnyRsStructOrEnumItemElement;

    fn element(&self) -> &AnyRsStructOrEnumItemElement {
        &self.adt
    }

    fn family_name(&self) -> String {
        self.text.clone()
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &AnyRsStructOrEnumItemElement) {
        todo!()
    }
}
