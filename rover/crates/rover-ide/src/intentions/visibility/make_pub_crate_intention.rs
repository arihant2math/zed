//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/visibility/MakePubCrateIntention.kt

use rover_core::psi::ext::{RsElementExt, RsVisibility, RsVisible};
use rover_db::RoverDb;

use crate::framework::action::ActionContext;
use crate::intentions::visibility::change_visibility_intention::{
    AnyRsVisibilityOwner, ChangeVisibilityIntention, Context, make_public,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct MakePubCrateIntention;

impl ChangeVisibilityIntention for MakePubCrateIntention {
    fn visibility(&self) -> &'static str {
        "pub(crate)"
    }

    fn is_applicable(&self, db: &RoverDb, element: &AnyRsVisibilityOwner) -> bool {
        match element.visibility(db) {
            RsVisibility::Restricted(in_mod) => Some(in_mod) != element.crate_root(db),
            RsVisibility::Private | RsVisibility::Public => true,
        }
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, context: Context) {
        make_public(ctx, &context.element, true);
    }
}
