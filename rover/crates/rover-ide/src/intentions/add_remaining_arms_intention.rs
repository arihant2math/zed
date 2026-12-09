//! Ported from intellij-rust: src/main/kotlin/org/rust/ide/intentions/AddRemainingArmsIntention.kt

use rover_base::bundle::RsBundle;
use rover_core::check_match::{CheckMatchUtilsRsMatchExprExt, Pattern};
use rover_core::psi::element::PsiNode;
use rover_db::RoverDb;
use rover_syntax::ast_traits::AstNode;
use rover_syntax::generated::nodes::{RsExpr, RsMatchBody, RsMatchExpr};
use rover_syntax::red::SyntaxToken;

use crate::fixes::add_remaining_arms_fix::{AddRemainingArmsFix, ArmsInsertionPlace};
use crate::framework::action::ActionContext;
use crate::framework::editor::Editor;
use crate::intentions::RsElementBaseIntentionAction;

#[derive(Debug, Clone, Copy, Default)]
pub struct AddRemainingArmsIntention;

pub struct AddRemainingArmsIntentionContext {
    pub match_expr: PsiNode<RsMatchExpr>,
    pub expr: PsiNode<RsExpr>,
    pub patterns: Vec<Pattern>,
    pub place: ArmsInsertionPlace,
}

impl RsElementBaseIntentionAction for AddRemainingArmsIntention {
    type Ctx = AddRemainingArmsIntentionContext;

    fn text(&self) -> String {
        RsBundle::message("intention.name.add.remaining.patterns", &[])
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
        let parent = element.parent()?;
        let match_expr = match RsMatchBody::cast(parent.clone()) {
            Some(body) => RsMatchExpr::cast(body.syntax().parent()?)?,
            None => RsMatchExpr::cast(parent)?,
        };

        // `RsNonExhaustiveMatchInspection` registers its quick fixes only for the `match` keyword.
        // At the same time, the platform shows these quick fixes even when the caret is located
        // just after the keyword, i.e. `match/*caret*/`.
        // So the intention is disabled for such a range not to offer two identical actions.
        if match_expr.match_().is_some_and(|keyword| {
            keyword
                .text_range()
                .contains_inclusive(editor.caret_offset())
        }) {
            return None;
        }

        let match_expr = PsiNode::new(match_expr);
        let expr = match_expr.expr(db)?;
        let patterns = match_expr.check_exhaustive(db)?;
        let place = AddRemainingArmsFix::find_arms_insertion_place_in(db, &match_expr)?;
        Some(AddRemainingArmsIntentionContext {
            match_expr,
            expr,
            patterns,
            place,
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

impl AddRemainingArmsIntention {
    fn create_quick_fix(
        &self,
        match_expr: &PsiNode<RsMatchExpr>,
        patterns: Vec<Pattern>,
    ) -> AddRemainingArmsFix {
        AddRemainingArmsFix::new(match_expr.clone(), patterns)
    }
}
