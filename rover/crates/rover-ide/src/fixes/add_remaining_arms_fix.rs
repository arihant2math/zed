//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/fixes/AddRemainingArmsFix.kt

use rover_base::bundle::RsBundle;
use rover_core::check_match::Pattern;
use rover_core::psi::element::{AnyRsElement, PsiNode};
use rover_core::psi::rs_psi_factory::RsPsiFactory;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::{RsExpr, RsMatchArm, RsMatchExpr};

use crate::fixes::rs_quick_fix_base::RsQuickFixBase;
use crate::framework::action::ActionContext;
use crate::utils::psi_insertion_place::PsiInsertionPlace;

/// Where the new arms of a `match` go.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ArmsInsertionPlace {
    /// Into the existing body, after a comma terminating its last arm if it needs one.
    ToExistingBody {
        place_for_comma: Option<PsiInsertionPlace>,
        place_for_arms: PsiInsertionPlace,
    },
    /// Into a new body for a `match` that has none.
    AsNewBody { place_for_body: PsiInsertionPlace },
}

/// Adds arms for the given missing patterns to a `match`.
#[derive(Debug, Clone)]
pub struct AddRemainingArmsFix {
    match_: PsiNode<RsMatchExpr>,
    patterns: Vec<Pattern>,
}

impl AddRemainingArmsFix {
    pub fn new(match_: PsiNode<RsMatchExpr>, patterns: Vec<Pattern>) -> AddRemainingArmsFix {
        AddRemainingArmsFix { match_, patterns }
    }

    /// The name of the fix, IntelliJ-Rust's `AddRemainingArmsFix.NAME`.
    pub fn intention_name() -> String {
        RsBundle::message("intention.name.add.remaining.patterns", &[])
    }

    /// Adds the arms to `match_`, whose scrutinee is `expr`, at `place`, and imports the types
    /// they mention.
    pub fn invoke_with_place(
        &self,
        ctx: &mut ActionContext<'_>,
        match_: &PsiNode<RsMatchExpr>,
        expr: &PsiNode<RsExpr>,
        place: &ArmsInsertionPlace,
    ) {
        let new_arms = self.create_new_arms(ctx.db, &RsPsiFactory::new(), &match_.clone().into());
        insert_arms(ctx, match_, expr, place, new_arms);
    }

    /// One arm with a `todo!()` body for each missing pattern.
    pub fn create_new_arms(
        &self,
        db: &RoverDb,
        psi_factory: &RsPsiFactory,
        context: &AnyRsElement,
    ) -> Vec<RsMatchArm> {
        todo!()
    }

    /// Where arms can be added to `match_`; `None` if it has no scrutinee or nothing can be
    /// inserted.
    pub fn find_arms_insertion_place_in(
        db: &RoverDb,
        match_: &PsiNode<RsMatchExpr>,
    ) -> Option<ArmsInsertionPlace> {
        todo!()
    }
}

impl RsQuickFixBase for AddRemainingArmsFix {
    type Element = PsiNode<RsMatchExpr>;

    fn element(&self) -> &PsiNode<RsMatchExpr> {
        &self.match_
    }

    fn family_name(&self) -> String {
        AddRemainingArmsFix::intention_name()
    }

    fn text(&self) -> String {
        AddRemainingArmsFix::intention_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMatchExpr>) {
        todo!()
    }
}

/// Adds a single `_` arm to a `match`.
#[derive(Debug, Clone)]
pub struct AddWildcardArmFix {
    base: AddRemainingArmsFix,
}

impl AddWildcardArmFix {
    pub fn new(match_: PsiNode<RsMatchExpr>) -> AddWildcardArmFix {
        AddWildcardArmFix {
            base: AddRemainingArmsFix::new(match_, Vec::new()),
        }
    }

    /// The name of the fix, IntelliJ-Rust's `AddWildcardArmFix.NAME`.
    pub fn intention_name() -> String {
        RsBundle::message("intention.name.add.pattern", &[])
    }

    /// Adds the `_` arm to `match_`, whose scrutinee is `expr`, at `place`.
    pub fn invoke_with_place(
        &self,
        ctx: &mut ActionContext<'_>,
        match_: &PsiNode<RsMatchExpr>,
        expr: &PsiNode<RsExpr>,
        place: &ArmsInsertionPlace,
    ) {
        let new_arms = self.create_new_arms(ctx.db, &RsPsiFactory::new(), &match_.clone().into());
        insert_arms(ctx, match_, expr, place, new_arms);
    }

    /// The `_ => {}` arm.
    pub fn create_new_arms(
        &self,
        db: &RoverDb,
        psi_factory: &RsPsiFactory,
        context: &AnyRsElement,
    ) -> Vec<RsMatchArm> {
        todo!()
    }
}

impl RsQuickFixBase for AddWildcardArmFix {
    type Element = PsiNode<RsMatchExpr>;

    fn element(&self) -> &PsiNode<RsMatchExpr> {
        &self.base.match_
    }

    fn family_name(&self) -> String {
        AddWildcardArmFix::intention_name()
    }

    fn text(&self) -> String {
        AddWildcardArmFix::intention_name()
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, element: &PsiNode<RsMatchExpr>) {
        todo!()
    }
}

/// Inserts `new_arms` into `match_` at `place` and imports the types of the scrutinee `expr`
/// they may mention.
fn insert_arms(
    ctx: &mut ActionContext<'_>,
    match_: &PsiNode<RsMatchExpr>,
    expr: &PsiNode<RsExpr>,
    place: &ArmsInsertionPlace,
    new_arms: Vec<RsMatchArm>,
) {
    todo!()
}
