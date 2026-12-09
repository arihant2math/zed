//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/visibility/MakePubIntention.kt

use rover_core::psi::ext::{RsVisibility, RsVisible};
use rover_db::RoverDb;

use crate::framework::action::ActionContext;
use crate::intentions::visibility::change_visibility_intention::{
    AnyRsVisibilityOwner, ChangeVisibilityIntention, Context, make_public,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct MakePubIntention;

impl ChangeVisibilityIntention for MakePubIntention {
    fn visibility(&self) -> &'static str {
        "pub"
    }

    fn is_applicable(&self, db: &RoverDb, element: &AnyRsVisibilityOwner) -> bool {
        element.visibility(db) != RsVisibility::Public
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, context: Context) {
        make_public(ctx, &context.element, false);
    }
}
