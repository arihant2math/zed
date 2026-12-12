//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/MakePublicFix.kt

use rover_base::bundle::RsBundle;
use rover_core::psi::element::{FromPsiNode, PsiNode, RsNode};
use rover_db::RoverDb;

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::intentions::visibility::change_visibility_intention::{
    AnyRsVisibilityOwner, is_valid_visibility_owner, make_public,
};

/// Makes an item public, or `pub(crate)` if the use is within the same crate.
#[derive(Debug, Clone)]
pub struct MakePublicFix {
    element: PsiNode<RsNode>,
    within_one_crate: bool,
    text: String,
}

impl MakePublicFix {
    fn new(
        element: PsiNode<RsNode>,
        element_name: Option<&str>,
        within_one_crate: bool,
    ) -> MakePublicFix {
        let text = RsBundle::message("intention.name.make.public", &[&element_name.unwrap_or("")]);
        MakePublicFix {
            element,
            within_one_crate,
            text,
        }
    }

    /// The fix for `visible`, an `RsVisibilityOwner`, if its visibility can be changed.
    pub fn create_if_compatible(
        db: &RoverDb,
        visible: &PsiNode<RsNode>,
        element_name: Option<&str>,
        crate_restricted: bool,
    ) -> Option<MakePublicFix> {
        let owner = AnyRsVisibilityOwner::from_psi_node(visible.clone())?;
        if !is_valid_visibility_owner(db, &owner) {
            return None;
        }
        Some(MakePublicFix::new(
            visible.clone(),
            element_name,
            crate_restricted,
        ))
    }
}

impl RsQuickFixBase for MakePublicFix {
    type Element = PsiNode<RsNode>;

    fn element(&self) -> &PsiNode<RsNode> {
        &self.element
    }

    fn family_name(&self) -> String {
        RsBundle::message("intention.family.name.make.public", &[])
    }

    fn text(&self) -> String {
        self.text.clone()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsNode>) {
        let Some(owner) = AnyRsVisibilityOwner::from_psi_node(element.clone()) else {
            return;
        };
        make_public(ctx, &owner, self.within_one_crate);
    }
}
