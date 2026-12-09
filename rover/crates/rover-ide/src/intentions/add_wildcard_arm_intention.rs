//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddWildcardArmIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::check_match::Pattern;
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::generated::nodes::RsMatchExpr;
use rover_syntax::red::SyntaxToken;

use crate::fixes::add_remaining_arms_fix::AddWildcardArmFix;
use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::{
    AddRemainingArmsIntention, AddRemainingArmsIntentionContext, RsElementBaseIntentionAction,
};

/// Like [`crate::intentions::AddRemainingArmsIntention`], but adds a single `_` arm and only to
/// a `match` that already has arms.
#[derive(Debug, Clone, Copy, Default)]
pub struct AddWildcardArmIntention;

impl RsElementBaseIntentionAction for AddWildcardArmIntention {
    type Ctx = AddRemainingArmsIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.pattern", &[])
    }

    fn family_name(&self) -> String {
        self.text()
    }

    fn find_applicable_context(
        &self,
        db: &RoverDb,
        editor: &Editor,
        element: &SyntaxToken,
    ) -> Option<AddRemainingArmsIntentionContext> {
        AddRemainingArmsIntention
            .find_applicable_context(db, editor, element)
            .filter(|ctx| {
                ctx.match_expr
                    .syntax_node(db)
                    .match_body()
                    .is_some_and(|body| body.match_arm_list().next().is_some())
            })
    }

    fn invoke(&self, ctx: &mut ActionContext<'_>, applicable: AddRemainingArmsIntentionContext) {
        self.create_quick_fix(&applicable.match_expr, applicable.patterns)
            .invoke_with_place(
                ctx,
                &applicable.match_expr,
                &applicable.expr,
                &applicable.place,
            );
    }
}

impl AddWildcardArmIntention {
    fn create_quick_fix(
        &self,
        match_expr: &PsiNode<RsMatchExpr>,
        _patterns: Vec<Pattern>,
    ) -> AddWildcardArmFix {
        AddWildcardArmFix::new(match_expr.clone())
    }
}
