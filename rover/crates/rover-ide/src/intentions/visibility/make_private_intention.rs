//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/visibility/MakePrivateIntention.kt

use rover_core::psi::ext::{RsVisibility, RsVisible};
use rover_db::RoverDb;

use crate::framework::action::ActionContext;
use crate::intentions::visibility::change_visibility_intention::{
    AnyRsVisibilityOwner, ChangeVisibilityIntention, Context, make_private,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct MakePrivateIntention;

impl ChangeVisibilityIntention for MakePrivateIntention {
    fn visibility(&self) -> &'static str {
        "private"
    }

    fn is_applicable(&self, db: &RoverDb, element: &AnyRsVisibilityOwner) -> bool {
        element.visibility(db) != RsVisibility::Private
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, context: Context) {
        make_private(ctx, &context.element);
    }
}
